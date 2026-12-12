#!/usr/bin/env python3
"""annref.py: reference checker for the blog annotation layer.

Spec: ../annotation-syntax.md. Python standard library only.

Always run with -I (isolated mode):
  python3 -I annref.py test   [CASES_DIR]   run the conformance suite (default: ./cases)
  python3 -I annref.py check  FILE          validate one entry; print the derived model as JSON
  python3 -I annref.py render FILE          print the HTML sketch render-core would emit
  python3 -I annref.py canon  FILE          print the canonical source
  python3 -I annref.py page   FILE          print a whole test page: head metadata, noscript
                                            treatment (AN20) and ann-focus.js inlined

Scope: the envelope, the annotation layer and the notes part are implemented
exactly as specified. Markdown is a documented SUBSET (spec section 5.4):
paragraphs, ATX headings, fenced code blocks, emphasis/strong (runs of 1-2),
code spans, inline links, images, backslash escapes, entities, raw-HTML tags,
inline math $...$ and display math $$...$$. That is enough to locate every
content atom, which is what AN8, AN16 and the segment model need.
"""
import html
import itertools
import json
import os
import re
import sys
import tomllib

PARTS = ("title", "subtitle", "body", "notes")
SPAN_PARTS = ("title", "subtitle", "body")
PART_RANK = {"title": 0, "subtitle": 1, "body": 2}
ID = r"[a-z][a-z0-9-]{0,31}"
SIGIL = "[]{"
ESC_TOKEN = "[]{ann-esc}"
TOKEN = re.compile(r"\[\]\{(?:(ann-start|ann-end)=(" + ID + r")|(ann-esc))\}")
FENCE = re.compile(r"::: (title|subtitle|body|notes)")
ENV_ESC = re.compile(r"\\*:::")     # written with one extra leading backslash
ENV_UNESC = re.compile(r"\\+:::")   # read: drop one leading backslash
NOTE_DEF = re.compile(r"\[\^(" + ID + r")\]:(?:[ \t]+(.*))?")
ENTITY = re.compile(r"&(?:#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});")
CODE_FENCE = re.compile(r"(`{3,}|~{3,})([^`]*)$")
ATX = re.compile(r"(#{1,6})(?:[ \t]+|$)")
PUNCT = set("!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~")
NOTE_ELEMENTS = {"em", "strong", "a"}   # inline code is an atom (allowed)
_uid = itertools.count(1)


def diag(diags, code, msg, part=None):
    diags.append({"code": code, "msg": msg, "part": part})


# --------------------------------------------------------------------------
# Layer 1: envelope (front matter + parts)
# --------------------------------------------------------------------------
def parse_envelope(src, diags):
    src = src.replace("\r\n", "\n")
    if src.startswith("﻿"):
        src = src[1:]
    lines = src.split("\n")
    if lines and lines[-1] == "":
        lines.pop()
    i, front, parts, last = 0, None, {}, -1
    if lines and lines[0] == "+++":
        try:
            j = lines.index("+++", 1)
        except ValueError:
            diag(diags, "E-ENV", "front matter is not closed")
            return None, {}
        front, i = "\n".join(lines[1:j]), j + 1
    while i < len(lines):
        if not lines[i].strip():
            i += 1
            continue
        m = FENCE.fullmatch(lines[i])
        if not m:
            diag(diags, "E-ENV", f"line {i + 1}: expected a part fence, got {lines[i]!r}")
            return front, parts
        name = m.group(1)
        if PARTS.index(name) <= last:
            diag(diags, "E-ENV", f"line {i + 1}: part '{name}' duplicated or out of order")
            return front, parts
        last = PARTS.index(name)
        j, content = i + 1, []
        while j < len(lines) and lines[j] != ":::":
            line = lines[j]
            if FENCE.fullmatch(line):
                diag(diags, "E-ENV", f"line {j + 1}: part '{name}' not closed before the next fence")
                return front, parts
            if ENV_UNESC.match(line):
                line = line[1:]
            content.append(line)
            j += 1
        if j == len(lines):
            diag(diags, "E-ENV", f"part '{name}' is not closed")
            return front, parts
        parts[name] = "".join(l + "\n" for l in content)
        i = j + 1
    for req in ("title", "body"):
        if req not in parts:
            diag(diags, "E-ENV", f"required part '{req}' is missing")
    return front, parts


# --------------------------------------------------------------------------
# Layer 2: annotation tokens (Markdown-agnostic)
# --------------------------------------------------------------------------
def lex(text):
    """Return (clean_text, markers, bad_token_offsets)."""
    out, markers, bad, i, n = [], [], [], 0, 0
    while True:
        k = text.find(SIGIL, i)
        if k < 0:
            out.append(text[i:])
            break
        out.append(text[i:k])
        n += k - i
        m = TOKEN.match(text, k)
        if m is None:                       # E-LEX; recover by reading it literally
            bad.append(k)
            out.append(SIGIL)
            n += 3
            i = k + 3
            continue
        if m.group(3):
            out.append(SIGIL)
            n += 3
        else:
            markers.append({"kind": "start" if m.group(1) == "ann-start" else "end",
                            "id": m.group(2), "off": n})
        i = m.end()
    return "".join(out), markers, bad


def annotate(clean, inserts):
    """Inverse of lex(): insert (offset, rank, token) triples, escape literal sigils."""
    out, prev = [], 0
    for off, _, tok in sorted(inserts):
        out.append(clean[prev:off].replace(SIGIL, ESC_TOKEN))
        out.append(tok)
        prev = off
    out.append(clean[prev:].replace(SIGIL, ESC_TOKEN))
    return "".join(out)


# --------------------------------------------------------------------------
# Layer 3: Markdown + math subset -> content atoms with byte ranges
# --------------------------------------------------------------------------
def find_backticks(s, i, hi, n):
    j = i
    while j < hi:
        if s[j] == "`":
            k = j
            while k < hi and s[k] == "`":
                k += 1
            if k - j == n:
                return j
            j = k
        else:
            j += 1
    return -1


def scan_inline_math(s, i, hi):
    """Pandoc tex_math_dollars rule. s[i] == '$' and s[i+1] != '$'."""
    if i + 1 >= hi or s[i + 1].isspace() or s[i + 1] == "$":
        return -1
    j = i + 1
    while j < hi:
        c = s[j]
        if c == "\\":
            j += 2
            continue
        if c == "$" and not s[j - 1].isspace() and not (j + 1 < hi and s[j + 1].isdigit()):
            return j + 1
        j += 1
    return -1


def scan_link(s, i, hi):
    """s[i] == '['. Return (text_lo, text_hi, href, end) for [text](href), else None."""
    depth, j = 0, i
    while j < hi:
        c = s[j]
        if c == "\\":
            j += 2
            continue
        if c == "`":
            k = j
            while k < hi and s[k] == "`":
                k += 1
            close = find_backticks(s, k, hi, k - j)
            j = close + (k - j) if close >= 0 else k
            continue
        if c == "[":
            depth += 1
        elif c == "]":
            depth -= 1
            if depth == 0:
                if j + 1 < hi and s[j + 1] == "(":
                    e = s.find(")", j + 2, hi)
                    if e > 0 and "\n" not in s[j + 2:e]:
                        return i + 1, j, s[j + 2:e].strip(), e + 1
                return None
        j += 1
    return None


def parse_inline(s, lo, hi, mask):
    """Atoms of s[lo:hi]. Each atom: kind, start, end, text, rel (element path)."""
    items, i = [], lo

    def text(a, b, t, rel=()):
        items.append({"kind": "text", "start": a, "end": b, "text": t, "rel": rel})

    while i < hi:
        if i in mask:
            i += 1
            continue
        c = s[i]
        if c == "\n":
            items.append({"kind": "soft", "start": i, "end": i + 1, "text": "\n", "rel": ()})
            i += 1
        elif c == "\\" and i + 1 < hi and s[i + 1] in PUNCT:
            text(i, i + 2, s[i + 1])
            i += 2
        elif c == "`":
            j = i
            while j < hi and s[j] == "`":
                j += 1
            close = find_backticks(s, j, hi, j - i)
            if close < 0:
                for k in range(i, j):
                    text(k, k + 1, "`")
                i = j
                continue
            a, b = j, close
            if b - a >= 2 and s[a] == " " and s[b - 1] == " " and s[a:b].strip():
                a, b = a + 1, b - 1             # CommonMark strips one space each side
            end = close + (j - i)               # AN16: the whole code span is one atom
            items.append({"kind": "code", "start": i, "end": end,
                          "text": s[a:b].replace("\n", " "), "rel": ()})
            i = end
        elif c == "$" and s.startswith("$$", i):
            j = s.find("$$", i + 2, hi)
            if j > i + 2:
                items.append({"kind": "math", "display": True, "start": i, "end": j + 2,
                              "tex": s[i + 2:j].strip(), "rel": ()})
                i = j + 2
            else:
                text(i, i + 1, "$")
                text(i + 1, i + 2, "$")
                i += 2
        elif c == "$":
            j = scan_inline_math(s, i, hi)
            if j > 0:
                items.append({"kind": "math", "display": False, "start": i, "end": j,
                              "tex": s[i + 1:j - 1], "rel": ()})
                i = j
            else:
                text(i, i + 1, "$")
                i += 1
        elif c == "!" and s.startswith("![", i) and scan_link(s, i + 1, hi):
            tlo, thi, href, end = scan_link(s, i + 1, hi)
            items.append({"kind": "image", "start": i, "end": end, "alt": s[tlo:thi],
                          "src": href, "rel": ()})
            i = end
        elif c == "[" and scan_link(s, i, hi):
            tlo, thi, href, end = scan_link(s, i, hi)
            el = ("a", next(_uid), href)
            for a in parse_inline(s, tlo, thi, mask):
                a["rel"] = (el,) + a["rel"]
                items.append(a)
            i = end
        elif c == "<" and i + 1 < hi and (s[i + 1].isalpha() or s[i + 1] in "/!") \
                and s.find(">", i, hi) > 0:
            j = s.find(">", i, hi)
            items.append({"kind": "html", "start": i, "end": j + 1, "text": s[i:j + 1], "rel": ()})
            i = j + 1
        elif c == "&" and ENTITY.match(s, i, hi):
            m = ENTITY.match(s, i, hi)
            text(i, m.end(), html.unescape(m.group()))
            i = m.end()
        elif c in "*_":
            j = i
            while j < hi and s[j] == c:
                j += 1
            before = s[i - 1] if i > lo else " "
            after = s[j] if j < hi else " "
            left = not after.isspace() and (after not in PUNCT or before.isspace() or before in PUNCT)
            right = not before.isspace() and (before not in PUNCT or after.isspace() or after in PUNCT)
            if c == "*":
                can_open, can_close = left, right
            else:
                can_open = left and (not right or before in PUNCT)
                can_close = right and (not left or after in PUNCT)
            items.append({"kind": "delim", "ch": c, "n": j - i, "start": i, "end": j,
                          "open": can_open, "close": can_close})
            i = j
        else:
            text(i, i + 1, c)
            i += 1

    # Pair emphasis delimiters (simplified CommonMark: equal run lengths 1 or 2).
    stack, pair = [], {}
    for idx, it in enumerate(items):
        if it["kind"] != "delim" or it["n"] > 2:
            continue
        matched = False
        if it["close"]:
            for sp in range(len(stack) - 1, -1, -1):
                o = items[stack[sp]]
                if o["ch"] == it["ch"] and o["n"] == it["n"]:
                    pair[stack[sp]], pair[idx] = idx, stack[sp]
                    del stack[sp:]
                    matched = True
                    break
        if not matched and it["open"]:
            stack.append(idx)

    atoms, cur = [], []
    for idx, it in enumerate(items):
        if it["kind"] == "delim":
            if idx in pair and pair[idx] > idx:
                it["el"] = ("strong" if it["n"] == 2 else "em", next(_uid))
                cur.append(it["el"])
            elif idx in pair:
                cur.remove(items[pair[idx]]["el"])
            else:
                for k in range(it["start"], it["end"]):
                    atoms.append({"kind": "text", "start": k, "end": k + 1, "text": s[k],
                                  "rel": tuple(cur)})
            continue
        it["rel"] = tuple(cur) + it["rel"]
        atoms.append(it)
    return atoms


def line_table(s):
    rows, off = [], 0
    pieces = s.split("\n")
    if pieces and pieces[-1] == "":
        pieces.pop()
    for t in pieces:
        rows.append((off, t))
        off += len(t) + 1
    return rows


def ws_mask(rows):
    mask = set()
    for o, t in rows:
        lead = len(t) - len(t.lstrip(" \t"))
        trail = len(t) - len(t.rstrip(" \t"))
        mask.update(range(o, o + lead))
        mask.update(range(o + len(t) - trail, o + len(t)))
    return mask


def inline_block(s, rows, typ):
    if not rows:
        return {"type": typ, "atoms": []}
    lo, hi = rows[0][0], rows[-1][0] + len(rows[-1][1])
    atoms = parse_inline(s, lo, hi, ws_mask(rows))
    for a in atoms:
        a["path"] = a.pop("rel")
    if typ == "para" and len(atoms) == 1:
        if atoms[0]["kind"] == "image":
            typ = "figure"
        elif atoms[0]["kind"] == "math" and atoms[0]["display"]:
            typ = "mathblock"
    return {"type": typ, "atoms": atoms}


def parse_body(s):
    rows, blocks, i = line_table(s), [], 0
    while i < len(rows):
        off, t = rows[i]
        if not t.strip():
            i += 1
            continue
        m = CODE_FENCE.match(t)
        if m:
            fence = m.group(1)
            closer = re.compile(re.escape(fence[0]) + "{" + str(len(fence)) + r",}[ \t]*$")
            j = i + 1
            while j < len(rows) and not closer.match(rows[j][1]):
                j += 1
            last = rows[min(j, len(rows) - 1)]
            atom = {"kind": "codeblock", "start": off, "end": last[0] + len(last[1]),
                    "info": m.group(2).strip(), "path": (),
                    "text": "".join(t2 + "\n" for _, t2 in rows[i + 1:j])}
            blocks.append({"type": "codeblock", "atoms": [atom]})   # AN16: one block atom
            i = j + 1
            continue
        m = ATX.match(t)
        if m:
            b = inline_block(s, [(off + m.end(), t[m.end():])], "heading")
            b["level"] = len(m.group(1))
            blocks.append(b)
            i += 1
            continue
        j = i + 1
        while j < len(rows) and rows[j][1].strip() and not CODE_FENCE.match(rows[j][1]) \
                and not ATX.match(rows[j][1]):
            j += 1
        blocks.append(inline_block(s, rows[i:j], "para"))
        i = j
    return blocks


def parse_inline_part(s, name, diags):
    rows = line_table(s)
    nonblank = [k for k, (_, t) in enumerate(rows) if t.strip()]
    if not nonblank:
        return {"type": name, "atoms": []}
    rows = rows[nonblank[0]:nonblank[-1] + 1]
    if any(not t.strip() for _, t in rows):
        diag(diags, "E-ENV", f"part '{name}' must be a single paragraph", name)
    return inline_block(s, rows, name)


def atom_text(a):
    if a["kind"] == "math":
        return ("$$%s$$" if a["display"] else "$%s$") % a["tex"]
    if a["kind"] == "image":
        return "![%s]" % a["alt"]
    if a["kind"] == "code":
        return "`%s`" % a["text"]
    if a["kind"] == "codeblock":
        return "```%s\n%s```" % (a["info"], a["text"])
    return a["text"]


INDIVISIBLE = {"math": "E-MATH", "code": "E-CODE", "codeblock": "E-CODE"}   # AN8, AN16


# --------------------------------------------------------------------------
# Analysis: parse + validate + number + segment
# --------------------------------------------------------------------------
def load_parts(src, diags):
    front, raw = parse_envelope(src, diags)
    if any(d["code"] == "E-ENV" for d in diags):
        return None
    doc = {"front": front, "parts": {}, "notes": {}, "note_atoms": {}, "diags": diags, "fm": {}}
    try:
        doc["fm"] = tomllib.loads(front or "")
    except tomllib.TOMLDecodeError as e:
        diag(diags, "E-ENV", f"front matter is not valid TOML: {e}")
        return None
    for name in SPAN_PARTS:
        text = raw.get(name, "")
        clean, markers, bad = lex(text)
        for k in bad:
            diag(diags, "E-LEX", f"malformed annotation token at {name}+{k}: {text[k:k + 24]!r}", name)
        block = parse_body(clean) if name == "body" else [parse_inline_part(clean, name, diags)]
        atoms = []
        for bi, b in enumerate(block):
            for a in b["atoms"]:
                a["block"], a["idx"] = bi, len(atoms)
                atoms.append(a)
        doc["parts"][name] = {"src": text, "clean": clean, "blocks": block, "atoms": atoms,
                              "markers": markers}
    # notes part
    clean, markers, bad = lex(raw.get("notes", ""))
    for k in bad:
        diag(diags, "E-LEX", f"malformed annotation token in notes at {k}", "notes")
    for m in markers:
        diag(diags, "E-NOTE-MARKER", f"annotation marker for '{m['id']}' inside the notes part", "notes")
    for off, line in line_table(clean):
        if not line.strip():
            continue
        m = NOTE_DEF.fullmatch(line.rstrip(" \t"))
        if not m:
            diag(diags, "E-NOTE-SYNTAX", f"not a note definition: {line!r}", "notes")
            continue
        nid, content = m.group(1), (m.group(2) or "")
        if nid in doc["notes"]:
            diag(diags, "E-NOTE-DUP", f"note '{nid}' defined twice", "notes")
            continue
        doc["notes"][nid] = content
        if not content.strip():
            diag(diags, "W-NOTE-EMPTY", f"note '{nid}' is empty", "notes")
        lo = off + (m.start(2) if m.group(2) is not None else len(line))
        atoms = parse_inline(clean, lo, lo + len(content), set())
        for a in atoms:
            a["path"] = a.pop("rel")
            bad_el = [e[0] for e in a["path"] if e[0] not in NOTE_ELEMENTS]
            if a["kind"] in ("image", "html", "soft", "codeblock") or (a["kind"] == "math" and a["display"]) or bad_el:
                diag(diags, "E-NOTE-CONTENT",
                     f"note '{nid}': {a['kind']} {atom_text(a)!r} is not allowed (AN4)", "notes")
        doc["note_atoms"][nid] = atoms
    return doc


def locate(atoms, off):
    for a in atoms:
        if a["start"] < off < a["end"]:
            return None, a
    return sum(1 for a in atoms if a["end"] <= off), None


def analyse(src):
    diags = []
    doc = load_parts(src, diags)
    if doc is None:
        return {"diags": diags, "ok": False}
    spans = {}
    for name in SPAN_PARTS:
        p = doc["parts"][name]
        for m in p["markers"]:
            gap, inside = locate(p["atoms"], m["off"])
            m["part"], m["gap"] = name, gap
            if inside is not None:
                code = INDIVISIBLE.get(inside["kind"], "E-ATOM")
                diag(diags, code, f"{m['kind']} marker of '{m['id']}' falls inside "
                                  f"{inside['kind']} {atom_text(inside)!r}", name)
            spans.setdefault(m["id"], {"start": [], "end": []})[m["kind"]].append(m)
    ann = {}
    for aid, d in spans.items():
        if len(d["start"]) > 1 or len(d["end"]) > 1:
            diag(diags, "E-DUP-ID", f"ID '{aid}' has {len(d['start'])} start and "
                                    f"{len(d['end'])} end markers (one span per note, AN15)")
            continue
        if not d["start"]:
            diag(diags, "E-UNMATCHED-END", f"end marker of '{aid}' has no start marker")
            continue
        if not d["end"]:
            diag(diags, "E-UNMATCHED-START", f"start marker of '{aid}' has no end marker")
            continue
        s, e = d["start"][0], d["end"][0]
        if s["part"] != e["part"]:
            diag(diags, "E-CROSS-PART", f"'{aid}' starts in {s['part']} and ends in {e['part']}")
            continue
        if s["gap"] is None or e["gap"] is None:
            continue                                   # already reported E-MATH / E-CODE / E-ATOM
        if e["off"] < s["off"]:
            diag(diags, "E-END-BEFORE-START", f"end marker of '{aid}' precedes its start marker")
            continue
        if e["gap"] <= s["gap"]:
            diag(diags, "E-EMPTY", f"span '{aid}' covers no content")
            continue
        ann[aid] = {"part": s["part"], "gs": s["gap"], "ge": e["gap"]}
    for aid in sorted(set(spans) - set(doc["notes"])):
        diag(diags, "E-NOTE-MISSING", f"span '{aid}' has no note definition")
    for nid in sorted(set(doc["notes"]) - set(spans)):
        diag(diags, "E-NOTE-ORPHAN", f"note '{nid}' has no span")
    doc["ann"] = ann
    doc = finish(doc)
    if doc["ok"]:
        norm = src.replace("\r\n", "\n")
        norm = norm[1:] if norm.startswith("\ufeff") else norm
        if canonical(doc) != norm:
            diag(diags, "W-NONCANON", "source is valid but not in canonical form")
    return doc


def is_error(d):
    return d["code"].startswith("E-")


def finish(doc):
    diags = doc["diags"]
    doc["ok"] = not any(is_error(d) for d in diags)
    if not doc["ok"]:
        return doc
    ann = doc["ann"]
    order = sorted(ann, key=lambda i: (PART_RANK[ann[i]["part"]], ann[i]["gs"], ann[i]["ge"], i))
    doc["numbers"] = {aid: n for n, aid in enumerate(order, 1)}
    num = doc["numbers"]
    for name in SPAN_PARTS:
        p = doc["parts"][name]
        for a in p["atoms"]:
            a["cover"] = ()
        for aid in order:
            if ann[aid]["part"] == name:
                for a in p["atoms"][ann[aid]["gs"]:ann[aid]["ge"]]:
                    a["cover"] += (aid,)
        p["segments"] = build_segments(p["atoms"])
        p["ends_after"] = {}
        for aid in order:
            if ann[aid]["part"] == name:
                p["ends_after"].setdefault(ann[aid]["ge"] - 1, []).append(aid)
        for k in p["ends_after"]:
            p["ends_after"][k].sort(key=num.get)
    # AN12 self-check: lit segments of X are exactly X's atoms.
    for aid, a in ann.items():
        p = doc["parts"][a["part"]]
        lit = [x["idx"] for sg in p["segments"] if aid in sg["cover"] for x in sg["atoms"]]
        assert lit == list(range(a["gs"], a["ge"])), f"segment self-check failed for {aid}"
    return doc


def build_segments(atoms):
    segs = []
    for a in atoms:
        key = (a["block"], a["path"], a["cover"])
        solo = a["kind"] in ("math", "image", "html", "code", "codeblock")
        if solo or not segs or segs[-1]["solo"] or segs[-1]["key"] != key:
            segs.append({"key": key, "solo": solo, "atoms": [a], "block": a["block"],
                         "path": a["path"], "cover": a["cover"]})
        else:
            segs[-1]["atoms"].append(a)
    for sg in segs:
        sg["text"] = "".join(atom_text(a) for a in sg["atoms"])
    return segs


# --------------------------------------------------------------------------
# Derived views used by the conformance cases
# --------------------------------------------------------------------------
def marker_string(p, num):
    out, prev = [], None
    for a in p["atoms"]:
        if prev is not None and a["block"] != prev:
            out.append(" ¶ ")
        prev = a["block"]
        out.append(atom_text(a))
        for aid in p["ends_after"].get(a["idx"], []):
            out.append("[%d]" % num[aid])
    return "".join(out)


def focus_sets(doc):
    res = {}
    for aid, a in doc["ann"].items():
        res[aid] = [sg["text"] for sg in doc["parts"][a["part"]]["segments"] if aid in sg["cover"]]
    return res


def segment_list(p):
    return [[sg["text"], ">".join(e[0] for e in sg["path"]), list(sg["cover"])]
            for sg in p["segments"]]


# --------------------------------------------------------------------------
# Canonical serializer
# --------------------------------------------------------------------------
def annotate_part(doc, name):
    p, num, inserts = doc["parts"][name], doc["numbers"], []
    for aid, a in doc["ann"].items():
        if a["part"] != name:
            continue
        inserts.append((p["atoms"][a["gs"]]["start"], (1, num[aid]), "[]{ann-start=%s}" % aid))
        inserts.append((p["atoms"][a["ge"] - 1]["end"], (0, num[aid]), "[]{ann-end=%s}" % aid))
    return annotate(p["clean"], inserts)


def canonical(doc):
    out = []
    if doc["front"] is not None:
        out += ["+++"] + (doc["front"].split("\n") if doc["front"] else []) + ["+++"]
    for name in SPAN_PARTS:
        p = doc["parts"][name]
        if name == "subtitle" and not p["clean"].strip():
            continue
        lines = annotate_part(doc, name).split("\n")
        if lines and lines[-1] == "":
            lines.pop()
        out.append("::: " + name)
        out += ["\\" + l if ENV_ESC.match(l) else l for l in lines]
        out.append(":::")
    if doc["notes"]:
        out.append("::: notes")
        for nid in sorted(doc["notes"], key=lambda i: doc["numbers"].get(i, 0)):
            out.append(("[^%s]: %s" % (nid, doc["notes"][nid].replace(SIGIL, ESC_TOKEN))).rstrip())
        out.append(":::")
    return "\n".join(out) + "\n"


def model_key(doc):
    return (doc["front"],
            tuple(doc["parts"][n]["clean"] if (n != "subtitle" or doc["parts"][n]["clean"].strip())
                  else "" for n in SPAN_PARTS),
            tuple(sorted((k, v["part"], v["gs"], v["ge"]) for k, v in doc["ann"].items())),
            tuple(sorted((k, v.strip()) for k, v in doc["notes"].items())))


def from_model(clean_src, coverage):
    """Editor direction: annotation-free entry + per-ID coverage (atom ranges) -> doc."""
    diags = []
    doc = load_parts(clean_src, diags)
    if doc is None:
        return {"diags": diags, "ok": False}
    ann = {}
    for aid, ranges in coverage.items():
        ranges = sorted((r[0], r[1], r[2]) for r in ranges if r[2] > r[1])
        if not ranges:
            diag(diags, "E-EMPTY", f"'{aid}' covers nothing")
            continue
        if len({r[0] for r in ranges}) > 1:
            diag(diags, "E-CROSS-PART", f"'{aid}' covers content in several parts")
            continue
        merged = [list(ranges[0])]
        for part, a, b in ranges[1:]:
            if a <= merged[-1][2]:
                merged[-1][2] = max(merged[-1][2], b)
            else:
                merged.append([part, a, b])
        if len(merged) > 1:
            diag(diags, "E-DISCONTIGUOUS", f"'{aid}' covers {len(merged)} separate ranges (AN15)")
            continue
        ann[aid] = {"part": merged[0][0], "gs": merged[0][1], "ge": merged[0][2]}
    for aid in sorted(set(coverage) - set(doc["notes"])):
        diag(diags, "E-NOTE-MISSING", f"'{aid}' has no note")
    for nid in sorted(set(doc["notes"]) - set(coverage)):
        diag(diags, "E-NOTE-ORPHAN", f"note '{nid}' has no span")
    doc["ann"] = ann
    return finish(doc)


# --------------------------------------------------------------------------
# HTML sketch (behaviour and markup only; no visual design)
# --------------------------------------------------------------------------
def esc(t):
    return html.escape(t, quote=True)


def open_tag(el):
    if el[0] == "a":
        return '<a href="%s">' % esc(el[2])
    return "<%s>" % el[0]


def seg_attrs(cover):
    return ' class="ann-seg"' + (' data-ann="%s"' % " ".join(cover) if cover else "")


def math_html(a, tag="span"):
    kind = "display" if a["display"] else "inline"
    return '<%s class="math math-%s">%s</%s>' % (tag, kind, esc(a["tex"]), tag)


def marker_html(aid, n):
    return ('<sup class="ann-mark"><a class="ann-ref" id="ann-ref-%s" href="#ann-note-%s" '
            'data-ann-ref="%s" role="doc-noteref" aria-label="Note %d" '
            'aria-describedby="ann-note-%s-body">%d</a></sup>' % (aid, aid, aid, n, aid, n))


def inline_html(segs, ends_after, num, with_segments=True):
    out, cur = [], ()
    for sg in segs:
        path, c = sg["path"], 0
        while c < len(cur) and c < len(path) and cur[c] == path[c]:
            c += 1
        out += ["</%s>" % el[0] for el in reversed(cur[c:])]
        out += [open_tag(el) for el in path[c:]]
        cur = path
        a = sg["atoms"][0]
        if a["kind"] == "math":
            inner = math_html(a)
        elif a["kind"] == "image":
            inner = '<img src="%s" alt="%s">' % (esc(a["src"]), esc(a["alt"]))
        elif a["kind"] == "code":
            inner = "<code>%s</code>" % esc(a["text"])
        else:
            inner = esc(sg["text"])
        out.append("<span%s>%s</span>" % (seg_attrs(sg["cover"]), inner) if with_segments else inner)
        for aid in ends_after.get(sg["atoms"][-1].get("idx"), []):
            out.append(marker_html(aid, num[aid]))
    out += ["</%s>" % el[0] for el in reversed(cur)]
    return "".join(out)


def union(segs):
    seen = []
    for sg in segs:
        for x in sg["cover"]:
            if x not in seen:
                seen.append(x)
    return ' data-ann-in="%s"' % " ".join(seen)       # present (maybe empty) on every block


def render_block(p, bi, b, num, indent):
    segs = [sg for sg in p["segments"] if sg["block"] == bi]
    ea = p["ends_after"]
    if b["type"] in ("figure", "mathblock", "codeblock"):
        sg = segs[0]
        a = sg["atoms"][0]
        marks = "".join(marker_html(x, num[x]) for x in ea.get(a["idx"], []))
        if b["type"] == "figure":
            inner = '<figure%s><img src="%s" alt="%s"></figure>' % (
                seg_attrs(sg["cover"]), esc(a["src"]), esc(a["alt"]))
        elif b["type"] == "codeblock":
            inner = "<pre%s><code>%s</code></pre>" % (seg_attrs(sg["cover"]), esc(a["text"]))
        else:
            inner = "<div%s>%s</div>" % (seg_attrs(sg["cover"]), math_html(a, "div"))
        return '%s<div class="ann-blk"%s>%s%s</div>' % (indent, union(segs), inner, marks)
    body = inline_html(segs, ea, num)
    tag = {"heading": "h%d" % (b.get("level", 1) + 1), "para": "p", "title": "h1",
           "subtitle": "p"}[b["type"]]
    cls = {"title": ' class="entry-title"', "subtitle": ' class="entry-subtitle"'}.get(b["type"], "")
    return "%s<%s%s%s>%s</%s>" % (indent, tag, cls, union(segs), body, tag)


def plain_text(atoms):
    """Plain text of atoms: formulas as TeX, pictures as alt text, raw HTML dropped."""
    parts, prev = [], None
    for x in atoms:
        if prev is not None and x["block"] != prev:
            parts.append(" ")
        prev = x["block"]
        k = x["kind"]
        parts.append(x["tex"] if k == "math" else x["alt"] if k == "image" else "" if k == "html"
                     else x["text"])
    return " ".join("".join(parts).split())


def excerpt(doc, aid):
    a = doc["ann"][aid]
    words = plain_text(doc["parts"][a["part"]]["atoms"][a["gs"]:a["ge"]]).split()
    return " ".join(words) if len(words) <= 12 else " ".join(words[:5]) + " \u2026 " + " ".join(words[-5:])


def clip(text, limit=160):
    if len(text) <= limit:
        return text
    cut = text[:limit - 1]
    return (cut[:cut.rfind(" ")] if " " in cut else cut) + "\u2026"


def page_meta(doc):
    """Head metadata (AN20), derived from the entry. Site-level values (URL, site name,
    default image, default language) come from site configuration and are not modelled."""
    fm, body = doc["fm"], doc["parts"]["body"]
    pic = next((a for a in body["atoms"] if a["kind"] == "image"
                and body["blocks"][a["block"]]["type"] == "figure"), None)
    meta = {"title": plain_text(doc["parts"]["title"]["atoms"]),
            "description": str(fm.get("description") or "").strip()
            or plain_text(doc["parts"]["subtitle"]["atoms"])
            or clip(plain_text(body["atoms"]))}
    if fm.get("image"):
        meta["image"], meta["image_alt"] = str(fm["image"]), str(fm.get("image_alt", ""))
    elif pic is not None:
        meta["image"], meta["image_alt"] = pic["src"], pic["alt"]
    if "date" in fm:
        meta["published"] = str(fm["date"])
    if "updated" in fm:
        meta["modified"] = str(fm["updated"])
    return meta


NOTICE = "This entry needs JavaScript. Turn on JavaScript in your browser to read it."


def render_page(doc, script):
    m = page_meta(doc)
    head = ['<meta charset="utf-8">',
            '<meta name="viewport" content="width=device-width, initial-scale=1">',
            "<title>%s</title>" % esc(m["title"]),
            '<meta name="description" content="%s">' % esc(m["description"]),
            '<meta property="og:type" content="article">',
            '<meta property="og:title" content="%s">' % esc(m["title"]),
            '<meta property="og:description" content="%s">' % esc(m["description"])]
    if "image" in m:
        head += ['<meta property="og:image" content="%s">' % esc(m["image"]),
                 '<meta property="og:image:alt" content="%s">' % esc(m["image_alt"])]
    for key, prop in (("published", "published_time"), ("modified", "modified_time")):
        if key in m:
            head.append('<meta property="article:%s" content="%s">' % (prop, esc(m[key])))
    head += ['<meta name="twitter:card" content="%s">' % ("summary_large_image" if "image" in m else "summary"),
             "<noscript><style>[data-requires-js]{display:none!important}</style></noscript>"]
    return "\n".join(["<!doctype html>", "<html>", "<head>"] + ["  " + h for h in head] +
                      ["</head>", "<body>",
                       '<noscript><div class="requires-js-notice"><p>%s</p></div></noscript>' % NOTICE,
                       render(doc), "<script>", script.rstrip("\n"), "</script>", "</body>", "</html>"])


def note_html(doc, nid):
    atoms = doc["note_atoms"][nid]
    segs = [{"path": a["path"], "atoms": [a], "cover": (), "text": atom_text(a)} for a in atoms]
    return inline_html(segs, {}, doc["numbers"], with_segments=False)


def render(doc):
    num, out = doc["numbers"], ['<article class="ann-entry" data-ann-entry data-requires-js>', "  <header>"]
    for name in ("title", "subtitle"):
        p = doc["parts"][name]
        if name == "subtitle" and not p["atoms"]:
            continue
        out.append(render_block(p, 0, p["blocks"][0], num, "    "))
    out += ["  </header>", '  <div class="entry-body">']
    p = doc["parts"]["body"]
    for bi, b in enumerate(p["blocks"]):
        out.append(render_block(p, bi, b, num, "    "))
    out += ["  </div>", '  <aside class="ann-notes" aria-label="Notes">', "    <ol>"]
    for nid in sorted(doc["notes"], key=num.get):
        n = num[nid]
        out += ['      <li class="ann-note" id="ann-note-%s" data-ann-note="%s">' % (nid, nid),
                '        <button type="button" class="ann-note-toggle" aria-pressed="false" '
                'aria-label="Note %d: highlight annotated text">%d</button>' % (n, n),
                '        <span class="ann-note-body" id="ann-note-%s-body">%s</span>' % (nid, note_html(doc, nid)),
                '        <span class="ann-sr-only">Annotates: “%s”</span>' % esc(excerpt(doc, nid)),
                '        <a class="ann-backref" href="#ann-ref-%s" aria-label="Back to note %d in the text">'
                '↩</a>' % (nid, n),
                "      </li>"]
    out += ["    </ol>", "  </aside>", "</article>"]
    return "\n".join(out)


# --------------------------------------------------------------------------
# Conformance runner
# --------------------------------------------------------------------------
RULES = ["E-ENV", "E-LEX", "E-UNMATCHED-START", "E-UNMATCHED-END", "E-END-BEFORE-START",
         "E-DUP-ID", "E-CROSS-PART", "E-MATH", "E-CODE", "E-ATOM", "E-EMPTY", "E-NOTE-MISSING",
         "E-NOTE-ORPHAN", "E-NOTE-DUP", "E-NOTE-SYNTAX", "E-NOTE-MARKER", "E-NOTE-CONTENT",
         "E-DISCONTIGUOUS", "W-NONCANON", "W-NOTE-EMPTY", "N-ORDER", "N-TIE", "N-MARKER",
         "N-ESC", "N-ENV-ESC", "N-CANON", "N-META"]
# AN6 is the suite itself. AN19 is behaviour only and is checked by browser_check.mjs, which
# also re-checks AN10, AN11, AN18 and the noscript half of AN20 in a real browser.
REQS = ["AN%d" % i for i in range(1, 21) if i not in (6, 19)]


def read_case(path):
    with open(path, encoding="utf-8") as f:
        raw = f.read()
    head, sections, cur = {}, {}, None
    for line in raw.split("\n"):
        m = re.fullmatch(r"----- (\w+)", line)
        if m:
            cur = m.group(1)
            sections[cur] = []
        elif cur is None:
            if ":" in line:
                k, v = line.split(":", 1)
                head[k.strip()] = v.strip()
        else:
            sections[cur].append(line)
    sec = {}
    for k, v in sections.items():
        while v and v[-1] == "":
            v.pop()
        sec[k] = "\n".join(v) + "\n"
    if "source-file" in head:
        with open(os.path.join(os.path.dirname(path), head["source-file"]), encoding="utf-8") as f:
            sec["source"] = f.read()
    return head, sec


def check_case(path):
    head, sec = read_case(path)
    exp = json.loads(sec["expect"])
    fails = []
    if head.get("kind") == "model":
        doc = from_model(sec["source"], json.loads(sec["coverage"]))
    else:
        doc = analyse(sec["source"])
    errors = sorted({d["code"] for d in doc["diags"] if is_error(d)})
    warnings = sorted({d["code"] for d in doc["diags"] if not is_error(d)})
    if not exp["valid"]:
        if doc["ok"]:
            fails.append("expected errors %s, but the entry validated" % exp["errors"])
        elif errors != sorted(exp["errors"]):
            fails.append("errors %s, expected %s" % (errors, sorted(exp["errors"])))
        return head, fails
    if not doc["ok"]:
        return head, ["unexpected errors: " + "; ".join(d["code"] + " " + d["msg"] for d in doc["diags"])]
    if warnings != sorted(exp.get("warnings", [])):
        fails.append("warnings %s, expected %s" % (warnings, sorted(exp.get("warnings", []))))
    if "numbers" in exp and doc["numbers"] != exp["numbers"]:
        fails.append("numbers %s, expected %s" % (doc["numbers"], exp["numbers"]))
    for part, want in exp.get("markers", {}).items():
        got = marker_string(doc["parts"][part], doc["numbers"])
        if got != want:
            fails.append("markers[%s] %r, expected %r" % (part, got, want))
    if "focus" in exp:
        got = focus_sets(doc)
        if got != exp["focus"]:
            fails.append("focus %s, expected %s" % (got, exp["focus"]))
    for part, want in exp.get("segments", {}).items():
        got = segment_list(doc["parts"][part])
        if got != want:
            fails.append("segments[%s] %s, expected %s" % (part, got, want))
    for nid, want in exp.get("notes_html", {}).items():
        got = note_html(doc, nid)
        if got != want:
            fails.append("notes_html[%s] %r, expected %r" % (nid, got, want))
    if "meta" in exp and page_meta(doc) != exp["meta"]:
        fails.append("meta %s, expected %s" % (page_meta(doc), exp["meta"]))
    if "notes_order" in exp:
        got = sorted(doc["notes"], key=doc["numbers"].get)
        if got != exp["notes_order"]:
            fails.append("notes_order %s, expected %s" % (got, exp["notes_order"]))
    # Round trip (spec 4.6): canonical form is a fixed point and preserves the model.
    canon = canonical(doc)
    doc2 = analyse(canon)
    if not doc2["ok"]:
        fails.append("canonical form does not validate: %s" % [d["code"] for d in doc2["diags"]])
    else:
        if model_key(doc2) != model_key(doc):
            fails.append("round trip changed the model")
        if canonical(doc2) != canon:
            fails.append("canonical form is not idempotent")
        if any(d["code"] == "W-NONCANON" for d in doc2["diags"]):
            fails.append("canonical form reported W-NONCANON")
        if render(doc2) != render(doc):
            fails.append("canonical form renders differently")
    if "canonical" in sec and canon != sec["canonical"]:
        fails.append("canonical source differs:\n--- got\n%s--- expected\n%s" % (canon, sec["canonical"]))
    if head.get("canonical") == "yes" and canon != sec["source"]:
        fails.append("source is marked canonical but re-serializes differently:\n%s" % canon)
    return head, fails


def run_tests(cases_dir):
    files = sorted(f for f in os.listdir(cases_dir) if f.endswith(".case"))
    passed, cover = 0, {}
    for f in files:
        try:
            head, fails = check_case(os.path.join(cases_dir, f))
        except Exception as e:                     # a crash is a failure, not a pass
            head, fails = {}, ["crash: %r" % e]
        for tag in head.get("covers", "").split():
            cover.setdefault(tag, []).append(f[:-5])
        if fails:
            print("FAIL %s" % f[:-5])
            for x in fails:
                print("     " + x.replace("\n", "\n     "))
        else:
            passed += 1
            print("pass %s" % f[:-5])
    print()
    missing = [t for t in REQS + RULES if t not in cover]
    print("Coverage: %d requirement IDs, %d rules; uncovered: %s"
          % (len(REQS), len(RULES), ", ".join(missing) if missing else "none"))
    for t in REQS + RULES:
        print("  %-20s %s" % (t, " ".join(cover.get(t, ["-"]))))
    print("  %-20s %s" % ("AN19", "browser_check.mjs only (narrow-screen scroll)"))
    print("  %-20s %s" % ("AN20", "+ browser_check.mjs (notice shown and article hidden only without JS)"))
    print()
    print("%d/%d cases pass" % (passed, len(files)))
    return passed == len(files) and not missing


def main(argv):
    if len(argv) < 2:
        print(__doc__)
        return 2
    cmd = argv[1]
    if cmd == "test":
        d = argv[2] if len(argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "cases")
        return 0 if run_tests(d) else 1
    with open(argv[2], encoding="utf-8") as f:
        doc = analyse(f.read())
    for d in doc["diags"]:
        print("%s %s" % (d["code"], d["msg"]), file=sys.stderr)
    if not doc["ok"]:
        return 1
    if cmd == "render":
        print(render(doc))
    elif cmd == "canon":
        sys.stdout.write(canonical(doc))
    elif cmd == "page":
        here = os.path.dirname(os.path.abspath(__file__))
        with open(os.path.join(here, "ann-focus.js"), encoding="utf-8") as f:
            print(render_page(doc, f.read()))
    elif cmd == "check":
        print(json.dumps({
            "numbers": doc["numbers"],
            "annotations": {k: dict(v, number=doc["numbers"][k]) for k, v in doc["ann"].items()},
            "markers": {n: marker_string(doc["parts"][n], doc["numbers"]) for n in SPAN_PARTS
                        if doc["parts"][n]["atoms"]},
            "focus": focus_sets(doc),
            "meta": page_meta(doc),
            "segments": {n: segment_list(doc["parts"][n]) for n in SPAN_PARTS if doc["parts"][n]["atoms"]},
        }, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
