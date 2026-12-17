#!/usr/bin/env python3
"""annref.py: reference checker for the blog annotation layer.

Spec: ../annotation-syntax.md. Python standard library only.

Always run with -I (isolated mode):
  python3 -I annref.py test   [CASES_DIR]   run the conformance suite (default: ./cases)
  python3 -I annref.py check  FILE          validate one entry; print the derived model as JSON
  python3 -I annref.py render FILE          print the HTML sketch render-core would emit
  python3 -I annref.py canon  FILE          print the canonical source
  python3 -I annref.py page   FILE [--style apa|chicago]
                                            print a whole test page: head metadata, noscript
                                            treatment (AN20), ann-focus.js and cite-popup.js inlined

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
import urllib.parse

PARTS = ("title", "subtitle", "body", "notes", "references", "excerpts")
DATA_PARTS = ("references", "excerpts")          # draft 3: TOML data, not lexed by L2
SPAN_PARTS = ("title", "subtitle", "body")
PART_RANK = {"title": 0, "subtitle": 1, "body": 2}
ID = r"[a-z][a-z0-9-]{0,31}"
SIGIL = "[]{"
ESC_TOKEN = "[]{ann-esc}"
TOKEN = re.compile(r"\[\]\{(?:(ann-start|ann-end|anchor-start|anchor-end|anchor-block)=(" + ID + r")"
                   r"|(ann-esc))\}")
FENCE = re.compile(r"::: (title|subtitle|body|notes|references|excerpts)")
REF_KEY = r"[A-Za-z0-9][A-Za-z0-9_-]{0,63}"
ENTRY_ID = r"[a-z0-9][a-z0-9-]{0,63}"
CITE_DEST = re.compile(r"cite:(" + REF_KEY + ")")
TX_DEST = re.compile(r"tx:(" + ENTRY_ID + r")#(" + ID + ")")
EX_DEST = re.compile(r"ex:(" + ID + ")")
SCHEMES = ("cite:", "tx:", "ex:")                # reserved image schemes (draft 3)
STYLES = ("chicago", "apa")                      # site-wide citation style (B4)
MEDIA_SRC = re.compile(r"<(?:img|video|audio|source)\b[^>]*?\bsrc=\"([^\"]*)\"", re.I)
UNSAFE = re.compile(r"<\s*/?\s*(?:script|style|iframe|object|embed|form)\b|\son[a-z]+\s*=|javascript:", re.I)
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
            fam, kind = m.group(1).split("-")
            markers.append({"kind": kind, "family": "ann" if fam == "ann" else "anchor",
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
            kind = "image"                       # draft 3: reserved schemes make other atoms
            if href.startswith(SCHEMES):
                kind = "cite" if href.startswith("cite:") else "embed"
            items.append({"kind": kind, "start": i, "end": end, "alt": s[tlo:thi],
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
        elif atoms[0]["kind"] == "embed":
            typ = "embed"                         # tx: / ex: alone in a paragraph
    start = lo + len(rows[0][1]) - len(rows[0][1].lstrip(" \t"))
    return {"type": typ, "atoms": atoms, "start": start}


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
            blocks.append({"type": "codeblock", "atoms": [atom], "start": off})   # AN16: one atom
            i = j + 1
            continue
        m = ATX.match(t)
        if m:
            b = inline_block(s, [(off + m.end(), t[m.end():])], "heading")
            b["level"], b["start"] = len(m.group(1)), off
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
        return {"type": name, "atoms": [], "start": 0}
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
    if a["kind"] == "cite":
        loc = locator(a)
        return "[@%s%s]" % (a["src"][5:], ", " + loc if loc else "")
    if a["kind"] == "embed":
        return "[%s]" % a["src"]
    return a["text"]


def locator(a):
    """Locator of a cite: atom = its image description, escapes resolved, spaces collapsed."""
    return " ".join(re.sub(r"\\([!-/:-@\[-`{-~])", r"\1", a["alt"]).split())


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
    check_header(doc["fm"], diags)
    doc["raw"] = {k: raw[k] for k in DATA_PARTS if k in raw}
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
        check_embeds(name, block, diags)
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
            if a["kind"] in ("image", "cite", "embed", "html", "soft", "codeblock") \
                    or (a["kind"] == "math" and a["display"]) or bad_el:
                diag(diags, "E-NOTE-CONTENT",
                     f"note '{nid}': {a['kind']} {atom_text(a)!r} is not allowed (AN4)", "notes")
        doc["note_atoms"][nid] = atoms
    doc["invalid"] = set()        # present but invalid: reported once, never also as missing
    doc["refs"] = load_references(doc["raw"].get("references", ""), diags, doc["invalid"])
    doc["captures"] = load_excerpts(doc["raw"].get("excerpts", ""), diags, doc["invalid"])
    return doc


HEADER_TYPES = {   # A7 well-known fields (all optional at this layer; absent means null)
    "id": "entry-id", "module": str, "format": str, "date": "date", "updated": "date",
    "draft": bool, "tags": "strings", "series": str, "part": "number",
    "description": str, "image": str, "image_alt": str, "lang": str}


def check_header(fm, diags):
    import datetime as dt
    for key, want in HEADER_TYPES.items():
        if key not in fm:
            continue
        v = fm[key]
        ok = {"entry-id": lambda: isinstance(v, str) and re.fullmatch(ENTRY_ID, v),
              "date": lambda: isinstance(v, (dt.date, dt.datetime)),
              "strings": lambda: isinstance(v, list) and all(isinstance(x, str) for x in v),
              "number": lambda: isinstance(v, (int, float)) and not isinstance(v, bool)}.get(
            want, lambda: isinstance(v, want) and (want is not int or not isinstance(v, bool)))()
        if not ok:
            diag(diags, "E-HEADER-TYPE", f"header field '{key}' has the wrong type: {v!r}")


def check_embeds(name, blocks, diags):
    """Placement and syntax of cite:, tx: and ex: atoms (draft 3)."""
    for b in blocks:
        for a in b["atoms"]:
            if a["kind"] not in ("cite", "embed"):
                continue
            if name != "body":
                diag(diags, "E-EMBED-PART", f"{a['src']!r} is allowed only in the body", name)
                continue
            if a["kind"] == "cite":
                if not CITE_DEST.fullmatch(a["src"]):
                    diag(diags, "E-EMBED-SYNTAX", f"bad citation target {a['src']!r}", name)
                continue
            if not (TX_DEST.fullmatch(a["src"]) or EX_DEST.fullmatch(a["src"])) or a["alt"].strip():
                diag(diags, "E-EMBED-SYNTAX", f"bad embed {atom_text(a)!r}", name)
            elif b["type"] != "embed":
                diag(diags, "E-EMBED-INLINE", f"{a['src']!r} must be alone in its paragraph", name)


def load_references(text, diags, invalid):
    if not text.strip():
        return {}
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        diag(diags, "E-REF-SYNTAX", f"references part is not valid TOML: {e}", "references")
        return {}
    refs = {}
    for key, item in data.items():
        if not re.fullmatch(REF_KEY, key) or not isinstance(item, dict) \
                or not isinstance(item.get("type"), str):
            diag(diags, "E-REF-SYNTAX", f"reference '{key}' needs a key like 'smith2020' and a CSL 'type'",
                 "references")
            invalid.add(("ref", key))
            continue
        refs[key] = item
    return refs


def load_excerpts(text, diags, invalid):
    import datetime as dt
    if not text.strip():
        return {}
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        diag(diags, "E-EX-SYNTAX", f"excerpts part is not valid TOML: {e}", "excerpts")
        return {}
    caps = {}
    for cid, c in data.items():
        def bad(why):
            diag(diags, "E-EX-SYNTAX", f"excerpt '{cid}': {why}", "excerpts")
        invalid.add(("ex", cid))          # removed again below if the capture is valid
        if not re.fullmatch(ID, cid) or not isinstance(c, dict):
            bad("capture IDs follow the annotation ID syntax and hold a table")
            continue
        sel = c.get("selector", {})
        quote = sel.get("quote", {}) if isinstance(sel, dict) else {}
        need = [("ref", str), ("source", str), ("html", str)]
        if any(not isinstance(c.get(k), t) for k, t in need) \
                or not isinstance(c.get("captured"), (dt.date, dt.datetime)) \
                or not isinstance(quote.get("exact"), str) \
                or not re.match(r"https?://", c.get("source", "")):
            bad("needs ref, source (http/https), captured (date), html and selector.quote.exact")
            continue
        media = c.get("media", [])
        if not isinstance(media, list) or any(
                not isinstance(m, dict) or not isinstance(m.get("src"), str)
                or m.get("choice") not in ("copy", "omit")
                or (m["choice"] == "copy" and not isinstance(m.get("file"), str)) for m in media):
            bad("media items need src and choice = \"copy\" (with file) or \"omit\"")
            continue
        if UNSAFE.search(c["html"]):
            diag(diags, "E-EX-UNSAFE", f"excerpt '{cid}': stored HTML is not sanitized", "excerpts")
            continue
        chosen = {m["src"] for m in media}
        missing = [u for u in MEDIA_SRC.findall(c["html"]) if u not in chosen]
        if missing:
            diag(diags, "E-EX-MEDIA", f"excerpt '{cid}': no copy/omit choice for {missing} (EX4)", "excerpts")
            continue
        caps[cid] = c
        invalid.discard(("ex", cid))
    return caps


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
    spans, araw = {}, {}
    for name in SPAN_PARTS:
        p = doc["parts"][name]
        for m in p["markers"]:
            gap, inside = locate(p["atoms"], m["off"])
            m["part"], m["gap"] = name, gap
            if inside is not None:
                code = INDIVISIBLE.get(inside["kind"], "E-ATOM")
                diag(diags, code, f"{m['family']} {m['kind']} marker '{m['id']}' falls inside "
                                  f"{inside['kind']} {atom_text(inside)!r}", name)
            if m["family"] == "ann":
                spans.setdefault(m["id"], {"start": [], "end": []})[m["kind"]].append(m)
            else:
                araw.setdefault(m["id"], {"start": [], "end": [], "block": []})[m["kind"]].append(m)
    doc["anchors"] = pair_anchors(doc, araw, diags)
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
    check_sources(doc, diags)
    doc = finish(doc)
    if doc["ok"]:
        norm = src.replace("\r\n", "\n")
        norm = norm[1:] if norm.startswith("\ufeff") else norm
        if canonical(doc) != norm:
            diag(diags, "W-NONCANON", "source is valid but not in canonical form")
    return doc


def pair_anchors(doc, araw, diags):
    """TR6: range anchors pair like annotation markers; a block anchor names a whole block."""
    anchors = {}
    for xid, d in araw.items():
        if len(d["start"]) > 1 or len(d["end"]) > 1 or len(d["block"]) > 1 \
                or (d["block"] and (d["start"] or d["end"])):
            diag(diags, "E-DUP-ID", f"anchor ID '{xid}' is used more than once in this entry")
            continue
        if d["block"]:
            m = d["block"][0]
            if m["gap"] is None:
                continue
            p = doc["parts"][m["part"]]
            hit = [bi for bi, b in enumerate(p["blocks"]) if b.get("start") == m["off"]]
            if not hit:
                diag(diags, "E-ANCHOR-BLOCK", f"block anchor '{xid}' is not at the start of a block")
                continue
            ats = p["blocks"][hit[0]]["atoms"]
            if not ats:
                diag(diags, "E-EMPTY", f"block anchor '{xid}' names an empty block")
                continue
            anchors[xid] = {"kind": "block", "part": m["part"], "block": hit[0],
                            "gs": ats[0]["idx"], "ge": ats[-1]["idx"] + 1}
            continue
        if not d["start"]:
            diag(diags, "E-UNMATCHED-END", f"anchor end '{xid}' has no start")
            continue
        if not d["end"]:
            diag(diags, "E-UNMATCHED-START", f"anchor start '{xid}' has no end")
            continue
        s, e = d["start"][0], d["end"][0]
        if s["part"] != e["part"]:
            diag(diags, "E-CROSS-PART", f"anchor '{xid}' starts in {s['part']} and ends in {e['part']}")
            continue
        if s["gap"] is None or e["gap"] is None:
            continue
        if e["off"] < s["off"]:
            diag(diags, "E-END-BEFORE-START", f"anchor end '{xid}' precedes its start")
            continue
        if e["gap"] <= s["gap"]:
            diag(diags, "E-EMPTY", f"anchor '{xid}' covers no content")
            continue
        anchors[xid] = {"kind": "range", "part": s["part"], "gs": s["gap"], "ge": e["gap"]}
    return anchors


def check_sources(doc, diags):
    """Citations and excerpts against the references and excerpts parts (B1, B5, EX1)."""
    refs, caps, used_refs, placed = doc["refs"], doc["captures"], set(), set()
    for a in doc["parts"]["body"]["atoms"]:
        if a["kind"] == "cite" and CITE_DEST.fullmatch(a["src"]):
            key = a["src"][5:]
            used_refs.add(key)
            if key not in refs and ("ref", key) not in doc["invalid"]:
                diag(diags, "E-REF-MISSING", f"citation of '{key}' has no entry in the references part")
        elif a["kind"] == "embed" and EX_DEST.fullmatch(a["src"]):
            cid = a["src"][3:]
            placed.add(cid)
            if cid not in caps and ("ex", cid) not in doc["invalid"]:
                diag(diags, "E-EX-MISSING", f"excerpt '{cid}' is not in the excerpts part")
    for cid, c in caps.items():
        used_refs.add(c["ref"])
        if c["ref"] not in refs and ("ref", c["ref"]) not in doc["invalid"]:
            diag(diags, "E-REF-MISSING", f"excerpt '{cid}' names reference '{c['ref']}', which is missing")
        if cid not in placed:
            diag(diags, "W-EX-UNUSED", f"excerpt '{cid}' is stored but not placed in the body")
    for key in sorted(set(refs) - used_refs):
        diag(diags, "W-REF-UNUSED", f"reference '{key}' is neither cited nor an excerpt's source")


def number_citations(doc):
    """B5: b-numbers in body order; same key + same locator reuse the number."""
    seen, firsts, lst, per_atom = {}, set(), [], {}
    for a in doc["parts"]["body"]["atoms"]:
        if a["kind"] != "cite":
            continue
        key = (a["src"][5:], locator(a))
        if key not in seen:
            seen[key] = "b%d" % (len(seen) + 1)
            lst.append((seen[key], key[0], key[1], "short" if key[0] in firsts else "full"))
            firsts.add(key[0])
        per_atom[a["idx"]] = seen[key]
        doc.setdefault("cite_occ", {})[a["idx"]] = len(per_atom)
        doc.setdefault("cite_first", {}).setdefault(seen[key], len(per_atom))
    doc["cite_of"], doc["citation_list"] = per_atom, lst


def is_error(d):
    return d["code"].startswith("E-")


def finish(doc):
    diags = doc["diags"]
    doc["ok"] = not any(is_error(d) for d in diags)
    if not doc["ok"]:
        return doc
    ann = doc["ann"]
    doc.setdefault("anchors", {})
    number_citations(doc)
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
        p["anchor_starts"], p["block_anchor"] = {}, {}
        for xid in sorted(doc["anchors"]):
            x = doc["anchors"][xid]
            if x["part"] == name and x["kind"] == "range":
                p["anchor_starts"].setdefault(x["gs"], []).append(xid)
            elif x["part"] == name:
                p["block_anchor"][x["block"]] = xid
        bounds = {g for x in doc["anchors"].values() if x["part"] == name and x["kind"] == "range"
                  for g in (x["gs"], x["ge"])}
        p["groups"] = cite_groups(p["atoms"], bounds)
        p["segments"] = build_segments(p["atoms"], set(p["anchor_starts"]), p["groups"])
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


def is_space(a):
    return a["kind"] == "soft" or (a["kind"] == "text" and a["text"] in (" ", "\t"))


def cite_groups(atoms, bounds):
    """DEC-15: maximal runs of adjacent citations, as {first idx: last idx}. Adjacent = same block,
    only whitespace atoms between, the same element path and cover set throughout, and no range
    anchor boundary (gap) between the first and the last member. Style-independent."""
    groups, cur, pending = {}, None, []
    def close():
        if cur and len(cur) > 1:
            groups[cur[0]["idx"]] = cur[-1]["idx"]
    for a in atoms:
        if a["kind"] == "cite":
            last = cur[-1] if cur else None
            ok = last is not None and all(
                x["block"] == last["block"] and x["path"] == last["path"] and x["cover"] == last["cover"]
                for x in pending + [a]) and not any(last["idx"] < g <= a["idx"] for g in bounds)
            if ok:
                cur.append(a)
            else:
                close()
                cur = [a]
            pending = []
        elif cur and is_space(a):
            pending.append(a)
        else:
            close()
            cur, pending = None, []
    close()
    return groups


def build_segments(atoms, cuts=frozenset(), groups=None):
    """cuts: atom indices where a range anchor starts; they also start a segment (draft 3).
    groups: adjacent-citation groups (DEC-15); each becomes one segment."""
    segs, groups, skip_to = [], groups or {}, -1
    for a in atoms:
        if a["idx"] <= skip_to:
            continue
        if a["idx"] in groups:
            skip_to = groups[a["idx"]]
            segs.append({"key": None, "solo": True, "atoms": atoms[a["idx"]:skip_to + 1], "block": a["block"],
                         "path": a["path"], "cover": a["cover"]})
            continue
        key = (a["block"], a["path"], a["cover"])
        solo = a["kind"] in ("math", "image", "html", "code", "codeblock", "cite", "embed")
        if solo or not segs or segs[-1]["solo"] or segs[-1]["key"] != key or a["idx"] in cuts:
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
    # Order at one offset (§1.9): annotation ends, anchor ends, block anchors, anchor starts,
    # annotation starts; annotations by number, anchors by ID.
    for aid, a in doc["ann"].items():
        if a["part"] != name:
            continue
        inserts.append((p["atoms"][a["gs"]]["start"], (4, num[aid], ""), "[]{ann-start=%s}" % aid))
        inserts.append((p["atoms"][a["ge"] - 1]["end"], (0, num[aid], ""), "[]{ann-end=%s}" % aid))
    for xid, x in doc.get("anchors", {}).items():
        if x["part"] != name:
            continue
        if x["kind"] == "block":
            inserts.append((p["blocks"][x["block"]]["start"], (2, 0, xid), "[]{anchor-block=%s}" % xid))
            continue
        inserts.append((p["atoms"][x["gs"]]["start"], (3, 0, xid), "[]{anchor-start=%s}" % xid))
        inserts.append((p["atoms"][x["ge"] - 1]["end"], (1, 0, xid), "[]{anchor-end=%s}" % xid))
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
    for name in DATA_PARTS:            # data parts are written back verbatim (TOML, §1.11)
        text = doc.get("raw", {}).get(name, "")
        if text.strip():
            lines = text.split("\n")
            if lines and lines[-1] == "":
                lines.pop()
            out += ["::: " + name] + ["\\" + l if ENV_ESC.match(l) else l for l in lines] + [":::"]
    return "\n".join(out) + "\n"


def model_key(doc):
    return (doc["front"],
            tuple(doc["parts"][n]["clean"] if (n != "subtitle" or doc["parts"][n]["clean"].strip())
                  else "" for n in SPAN_PARTS),
            tuple(sorted((k, v["part"], v["gs"], v["ge"]) for k, v in doc["ann"].items())),
            tuple(sorted((k, v.strip()) for k, v in doc["notes"].items())),
            tuple(sorted((k, v["kind"], v["part"], v["gs"], v["ge"]) for k, v in doc["anchors"].items())),
            tuple(sorted((k, v.strip()) for k, v in doc.get("raw", {}).items())))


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
    doc["ann"], doc["anchors"] = ann, {}
    check_sources(doc, diags)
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
            'aria-describedby="ann-note-%s_body">%d</a></sup>' % (aid, aid, aid, n, aid, n))


def inline_html(segs, ends_after, num, with_segments=True, ctx=None):
    out, cur = [], ()
    for sg in segs:
        path, c = sg["path"], 0
        while c < len(cur) and c < len(path) and cur[c] == path[c]:
            c += 1
        out += ["</%s>" % el[0] for el in reversed(cur[c:])]
        out += [open_tag(el) for el in path[c:]]
        cur = path
        a = sg["atoms"][0]
        if ctx and with_segments:
            out += [anchor_span(x) for x in ctx["part"]["anchor_starts"].get(a["idx"], [])]
        if a["kind"] == "cite" and len(sg["atoms"]) > 1:
            inner = group_html(ctx, sg["atoms"])
        elif a["kind"] == "cite":
            inner = cite_html(ctx, a)
        elif a["kind"] == "math":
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


def anchor_span(xid):
    return '<span class="anchor" id="anchor-%s"></span>' % xid


def render_block(p, bi, b, num, indent, ctx=None):
    ctx = dict(ctx or {"doc": None, "style": "chicago"}, part=p)
    segs = [sg for sg in p["segments"] if sg["block"] == bi]
    ea = p["ends_after"]
    bid = p.get("block_anchor", {}).get(bi)
    idattr = ' id="anchor-%s"' % bid if bid else ""
    if b["type"] in ("figure", "mathblock", "codeblock", "embed"):
        sg = segs[0]
        a = sg["atoms"][0]
        marks = "".join(marker_html(x, num[x]) for x in ea.get(a["idx"], []))
        spans = "".join(anchor_span(x) for x in p.get("anchor_starts", {}).get(a["idx"], []))
        if b["type"] == "figure":
            inner = '<figure%s><img src="%s" alt="%s"></figure>' % (
                seg_attrs(sg["cover"]), esc(a["src"]), esc(a["alt"]))
        elif b["type"] == "codeblock":
            inner = "<pre%s><code>%s</code></pre>" % (seg_attrs(sg["cover"]), esc(a["text"]))
        elif b["type"] == "embed":
            inner = embed_html(ctx, a, sg["cover"])
        else:
            inner = "<div%s>%s</div>" % (seg_attrs(sg["cover"]), math_html(a, "div"))
        return '%s<div class="ann-blk"%s%s>%s%s%s</div>' % (indent, idattr, union(segs), spans, inner, marks)
    body = inline_html(segs, ea, num, ctx=ctx)
    tag = {"heading": "h%d" % (b.get("level", 1) + 1), "para": "p", "title": "h1",
           "subtitle": "p"}[b["type"]]
    cls = {"title": ' class="entry-title"', "subtitle": ' class="entry-subtitle"'}.get(b["type"], "")
    return "%s<%s%s%s%s>%s</%s>" % (indent, tag, cls, idattr, union(segs), body, tag)


# ---- citations (B4-B6). Formatted text is a stand-in for Hayagriva's CSL output. ----
def ref_bits(ref):
    au = (ref.get("author") or [{}])[0]
    fam = au.get("family") or au.get("literal") or ref.get("title", "")
    try:
        year = str(ref["issued"]["date-parts"][0][0])
    except (KeyError, IndexError, TypeError):
        year = "n.d."
    return fam, au.get("given", ""), year, ref.get("title", "")


def chicago_note(ref, loc, form):
    fam, given, year, title = ref_bits(ref)
    tail = ", " + loc if loc else ""
    if form == "short":
        return "%s, %s%s." % (fam, title, tail)
    return "%s, %s (%s)%s." % ((given + " " + fam).strip(), title, year, tail)


def apa_intext(ref, loc):
    fam, _, year, _ = ref_bits(ref)
    return "(%s, %s%s)" % (fam, year, ", " + loc if loc else "")


def bib_entry(ref, style):
    fam, given, year, title = ref_bits(ref)
    url = (" " + ref["URL"]) if ref.get("URL") else ""
    if style == "apa":
        return "%s, %s (%s). %s.%s" % (fam, (given[:1] + ".") if given else "", year, title, url)
    return "%s, %s. %s. %s.%s" % (fam, given, title, year, url)


def bib_order(doc):
    return sorted(doc["refs"], key=lambda k: (ref_bits(doc["refs"][k])[0].lower(), ref_bits(doc["refs"][k])[2],
                                              ref_bits(doc["refs"][k])[3].lower(), k))


def cite_html(ctx, a):
    doc, style = ctx["doc"], ctx["style"]
    key, loc = a["src"][5:], locator(a)
    ref = doc["refs"][key]
    if ctx.get("fragment"):          # fragment profile: plain text, no numbers or pop-up
        text = apa_intext(ref, loc) if style == "apa" else "(%s)" % chicago_note(ref, loc, "short")[:-1]
        return "<cite>%s</cite>" % esc(text)
    occ = doc["cite_occ"][a["idx"]]
    if style == "apa":
        return ('<a class="cite" href="#ref-%s" id="cite-ref-%d" data-cite-ref="%s" '
                'aria-describedby="reftext-%s">%s</a>' % (key, occ, key, key, esc(apa_intext(ref, loc))))
    b = doc["cite_of"][a["idx"]]
    return ('<a class="cite" href="#cite-%s" id="cite-ref-%d" data-cite="%s" '
            'aria-describedby="cite-%s-text">[%s]</a>' % (b, occ, b, b, b))


def group_html(ctx, atoms):
    """DEC-15: APA merges a group into one parenthetical (members in CSL cluster order; the
    checker sorts by author, year, title). Chicago keeps one marker each, whitespace kept."""
    cites = [a for a in atoms if a["kind"] == "cite"]
    if ctx["style"] != "apa":
        return "".join(cite_html(ctx, a) if a["kind"] == "cite" else esc(a["text"]) for a in atoms)
    refs = ctx["doc"]["refs"]
    order = sorted(cites, key=lambda a: ref_bits(refs[a["src"][5:]])[:1] + ref_bits(refs[a["src"][5:]])[2:]
                   + (a["src"][5:],))
    inner = [apa_intext(refs[a["src"][5:]], locator(a))[1:-1] for a in order]
    if ctx.get("fragment"):
        return "<cite>(%s)</cite>" % esc("; ".join(inner))
    links = ['<a class="cite" href="#ref-%s" id="cite-ref-%d" data-cite-ref="%s" aria-describedby="reftext-%s">%s</a>'
             % (a["src"][5:], ctx["doc"]["cite_occ"][a["idx"]], a["src"][5:], a["src"][5:], esc(t))
             for a, t in zip(order, inner)]
    return '<span class="cite-group" data-cite-refs="%s">(%s)</span>' % (
        " ".join(a["src"][5:] for a in order), "; ".join(links))


# ---- embeds: transclusion placeholders and excerpts (TR, EX) ----
def as_of(c):
    v = c["captured"]
    return (v.date() if hasattr(v, "date") else v).isoformat()


def text_fragment_link(c):
    q = c["selector"]["quote"]
    enc = lambda t: urllib.parse.quote(t, safe="").replace("-", "%2D")
    pre, suf = q.get("prefix", "").strip(), q.get("suffix", "").strip()
    d = (enc(pre) + "-," if pre else "") + enc(q["exact"].strip()) + (",-" + enc(suf) if suf else "")
    return c["source"].split("#")[0] + "#:~:text=" + d


def excerpt_body(c):
    media = {m["src"]: m for m in c.get("media", [])}

    def sub(mo):
        m = media[mo.group(1)]
        if m["choice"] == "copy":
            return mo.group(0).replace('src="%s"' % mo.group(1), 'src="%s"' % m["file"])
        alt = re.search(r'alt="([^"]*)"', mo.group(0))
        return '<span class="ex-omitted">[%s: not copied]</span>' % (alt.group(1) if alt else "media")
    return re.sub(r'<(?:img|video|audio|source)\b[^>]*?\bsrc="([^"]*)"[^>]*>', sub, c["html"], flags=re.I)


def embed_html(ctx, a, cover):
    dann = ' data-ann="%s"' % " ".join(cover) if cover else ""
    m = TX_DEST.fullmatch(a["src"])
    if m:
        return ('<div class="ann-seg tx"%s data-tx-entry="%s" data-tx-anchor="%s">'
                "<!-- build adds data-tx-src, data-tx-hash and the fallback copy (TR5) --></div>"
                % (dann, m.group(1), m.group(2)))
    cid = a["src"][3:]
    c = ctx["doc"]["captures"][cid]
    link, day = text_fragment_link(c), as_of(c)
    cap = 'Source: <a href="%s">%s</a>' % (esc(link), esc(c.get("document", {}).get("title") or c["source"]))
    if c.get("archive"):
        cap += ' (<a href="%s">archived copy</a>)' % esc(c["archive"])
    cap += ', as of <time datetime="%s">%s</time>.' % (day, day)
    return ('<figure class="ann-seg ex"%s data-ex="%s"><blockquote cite="%s">%s</blockquote>'
            '<figcaption class="ex-attr">%s</figcaption></figure>'
            % (dann, cid, esc(c["source"]), excerpt_body(c), cap))


def fragment_html(doc, xid, style="chicago"):
    """Fragment profile (TR5): the anchored range as plain HTML, no annotation markup."""
    x = doc["anchors"][xid]
    p = doc["parts"][x["part"]]
    atoms = p["atoms"][x["gs"]:x["ge"]]
    ctx = {"doc": doc, "style": style, "fragment": True}
    out = []
    for bi in sorted({a["block"] for a in atoms}):
        b, ats = p["blocks"][bi], [a for a in atoms if a["block"] == bi]
        t, a = b["type"], ats[0]
        if t == "figure":
            out.append('<figure><img src="%s" alt="%s"></figure>' % (esc(a["src"]), esc(a["alt"])))
        elif t == "mathblock":
            out.append(math_html(a, "div"))
        elif t == "codeblock":
            out.append("<pre><code>%s</code></pre>" % esc(a["text"]))
        elif t == "embed" and TX_DEST.fullmatch(a["src"]):   # nested transclusion: link only
            m = TX_DEST.fullmatch(a["src"])
            out.append('<p class="tx-ref" data-tx-entry="%s" data-tx-anchor="%s"></p>' % (m.group(1), m.group(2)))
        elif t == "embed":
            c = doc["captures"][a["src"][3:]]
            out.append('<blockquote cite="%s">%s</blockquote>' % (esc(c["source"]), excerpt_body(c)))
        else:
            segs, skip_to = [], -1
            for y in ats:
                if y["idx"] <= skip_to:
                    continue
                end = min(p["groups"].get(y["idx"], y["idx"]), x["ge"] - 1)
                skip_to = end
                grp = p["atoms"][y["idx"]:end + 1]
                segs.append({"path": y["path"], "atoms": grp, "cover": (), "text": "".join(map(atom_text, grp))})
            tag = "h%d" % (b.get("level", 1) + 1) if t == "heading" else "p"
            out.append("<%s>%s</%s>" % (tag, inline_html(segs, {}, {}, with_segments=False, ctx=ctx), tag))
    return "".join(out)


def plain_text(atoms):
    """Plain text of atoms: formulas as TeX, pictures as alt text, raw HTML dropped."""
    parts, prev = [], None
    for x in atoms:
        if prev is not None and x["block"] != prev:
            parts.append(" ")
        prev = x["block"]
        k = x["kind"]
        parts.append(x["tex"] if k == "math" else x["alt"] if k == "image"
                     else "" if k in ("html", "cite", "embed") else x["text"])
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


def usable_image(src):
    """Spec 3.9 (DEC-25): the head uses an image only when it is a relative path inside
    the entry's folder; an external, absolute or data: image, or one whose `..` climbs
    above the folder, is not used (the site's default image is not modelled here)."""
    path = re.split(r"[#?]", src, maxsplit=1)[0]
    if re.search(r"%(?![0-9A-Fa-f]{2})", path):
        return False
    try:
        decoded = urllib.parse.unquote(path, errors="strict")
    except UnicodeDecodeError:
        return False
    for p in (path, decoded):
        if not p or p[0] in "/\\" or re.match(r"[A-Za-z][A-Za-z0-9+.-]*:", p):
            return False
    depth = 0
    for seg in decoded.split("/"):
        if seg == "..":
            depth -= 1
            if depth < 0:
                return False
        elif seg not in ("", "."):
            depth += 1
    return True


NOTICE = "This entry needs JavaScript. Turn on JavaScript in your browser to read it."


def render_page(doc, script, style="chicago"):
    m = page_meta(doc)
    head = ['<meta charset="utf-8">',
            '<meta name="viewport" content="width=device-width, initial-scale=1">',
            "<title>%s</title>" % esc(m["title"]),
            '<meta name="description" content="%s">' % esc(m["description"]),
            '<meta property="og:type" content="article">',
            '<meta property="og:title" content="%s">' % esc(m["title"]),
            '<meta property="og:description" content="%s">' % esc(m["description"])]
    image = "image" in m and usable_image(m["image"])
    if image:                      # spec 3.9 (DEC-25): an empty alt text counts as absent
        head.append('<meta property="og:image" content="%s">' % esc(m["image"]))
        if m["image_alt"]:
            head.append('<meta property="og:image:alt" content="%s">' % esc(m["image_alt"]))
    for key, prop in (("published", "published_time"), ("modified", "modified_time")):
        if key in m:
            head.append('<meta property="article:%s" content="%s">' % (prop, esc(m[key])))
    head += ['<meta name="twitter:card" content="%s">' % ("summary_large_image" if image else "summary"),
             "<noscript><style>[data-requires-js]{display:none!important}</style></noscript>"]
    return "\n".join(["<!doctype html>", "<html>", "<head>"] + ["  " + h for h in head] +
                      ["</head>", "<body>",
                       '<noscript><div class="requires-js-notice"><p>%s</p></div></noscript>' % NOTICE,
                       render(doc, style), "<script>", script.rstrip("\n"), "</script>", "</body>", "</html>"])


def note_html(doc, nid):
    atoms = doc["note_atoms"][nid]
    segs = [{"path": a["path"], "atoms": [a], "cover": (), "text": atom_text(a)} for a in atoms]
    return inline_html(segs, {}, doc["numbers"], with_segments=False)


def render(doc, style="chicago"):
    num, out = doc["numbers"], ['<article class="ann-entry" data-ann-entry data-requires-js>', "  <header>"]
    ctx = {"doc": doc, "style": style}
    for name in ("title", "subtitle"):
        p = doc["parts"][name]
        if name == "subtitle" and not p["atoms"]:
            continue
        out.append(render_block(p, 0, p["blocks"][0], num, "    ", ctx))
    out += ["  </header>", '  <div class="entry-body">']
    p = doc["parts"]["body"]
    for bi, b in enumerate(p["blocks"]):
        out.append(render_block(p, bi, b, num, "    ", ctx))
    out += ["  </div>", '  <aside class="ann-notes" aria-label="Notes">', "    <ol>"]
    for nid in sorted(doc["notes"], key=num.get):
        n = num[nid]
        out += ['      <li class="ann-note" id="ann-note-%s" data-ann-note="%s">' % (nid, nid),
                '        <button type="button" class="ann-note-toggle" aria-pressed="false" '
                'aria-label="Note %d: highlight annotated text">%d</button>' % (n, n),
                '        <span class="ann-note-body" id="ann-note-%s_body">%s</span>' % (nid, note_html(doc, nid)),
                '        <span class="ann-sr-only">Annotates: “%s”</span>' % esc(excerpt(doc, nid)),
                '        <a class="ann-backref" href="#ann-ref-%s" aria-label="Back to note %d in the text">'
                '↩</a>' % (nid, n),
                "      </li>"]
    out += ["    </ol>", "  </aside>"]
    refs = doc["refs"]
    if style == "chicago" and doc["citation_list"]:        # B5: citation list, b1., b2., ...
        out += ['  <section class="cite-list" aria-labelledby="cite-list-h">',
                '    <h2 id="cite-list-h">Citations</h2>', "    <ol>"]
        for b, key, loc, form in doc["citation_list"]:
            out.append('      <li id="cite-%s" data-cite="%s"><span class="cite-label">%s.</span> '
                       '<span class="cite-text" id="cite-%s-text">%s</span> <a class="cite-back" '
                       'href="#cite-ref-%d" aria-label="Back to citation %s in the text">\u21a9</a></li>'
                       % (b, b, b, b, esc(chicago_note(refs[key], loc, form)), doc["cite_first"][b], b))
        out += ["    </ol>", "  </section>"]
    if refs:                                                # B4: bibliography or reference list
        out += ['  <section class="bibliography" aria-labelledby="bib-h">',
                '    <h2 id="bib-h">%s</h2>' % ("References" if style == "apa" else "Bibliography"), "    <ul>"]
        for key in bib_order(doc):
            out.append('      <li id="ref-%s"><span id="reftext-%s">%s</span></li>'
                       % (key, key, esc(bib_entry(refs[key], style))))
        out += ["    </ul>", "  </section>"]
    if doc["citation_list"]:                               # one shared pop-up (B5, B6)
        out.append('  <div class="cite-pop" id="cite-pop" role="tooltip" aria-hidden="true" hidden></div>')
    out.append("</article>")
    return "\n".join(out)


# --------------------------------------------------------------------------
# Conformance runner
# --------------------------------------------------------------------------
RULES = ["E-ENV", "E-LEX", "E-UNMATCHED-START", "E-UNMATCHED-END", "E-END-BEFORE-START",
         "E-DUP-ID", "E-CROSS-PART", "E-MATH", "E-CODE", "E-ATOM", "E-EMPTY", "E-NOTE-MISSING",
         "E-NOTE-ORPHAN", "E-NOTE-DUP", "E-NOTE-SYNTAX", "E-NOTE-MARKER", "E-NOTE-CONTENT",
         "E-DISCONTIGUOUS", "W-NONCANON", "W-NOTE-EMPTY", "N-ORDER", "N-TIE", "N-MARKER",
         "N-ESC", "N-ENV-ESC", "N-CANON", "N-META",
         # draft 3
         "E-ANCHOR-BLOCK", "E-EMBED-INLINE", "E-EMBED-SYNTAX", "E-EMBED-PART", "E-REF-MISSING",
         "E-REF-SYNTAX", "E-EX-MISSING", "E-EX-SYNTAX", "E-EX-MEDIA", "E-EX-UNSAFE", "E-HEADER-TYPE",
         "W-REF-UNUSED", "W-EX-UNUSED", "N-CITE", "N-CITE-GROUP"]
# AN6 is the suite itself. AN19 is behaviour only and is checked by browser_check.mjs, which
# also re-checks AN10, AN11, AN18 and the noscript half of AN20 in a real browser.
REQS = ["AN%d" % i for i in range(1, 21) if i not in (6, 19)] + [
    "TR4", "TR5", "TR6", "B1", "B4", "B5", "B6", "EX1", "EX2", "EX3", "EX4", "EX6", "A7"]


def derived_views(doc, style="chicago"):
    """Draft-3 views compared against case expectations."""
    body = doc["parts"]["body"]
    anchors = {}
    for xid, x in doc["anchors"].items():
        p, out, prev = doc["parts"][x["part"]], [], None
        for a in p["atoms"][x["gs"]:x["ge"]]:
            if prev is not None and a["block"] != prev:
                out.append(" \u00b6 ")
            prev = a["block"]
            out.append(atom_text(a))
        anchors[xid] = {"kind": x["kind"], "part": x["part"], "text": "".join(out)}
    return {
        "anchors": anchors,
        "fragments": {xid: fragment_html(doc, xid, style) for xid in doc["anchors"]},
        "cites": [doc["cite_of"][a["idx"]] for a in body["atoms"] if a["kind"] == "cite"],
        "citation_list": {b: [k, loc, form] for b, k, loc, form in doc["citation_list"]},
        "bibliography": bib_order(doc),
        "cite_groups": [[a["src"][5:] for a in body["atoms"][i:j + 1] if a["kind"] == "cite"]
                        for i, j in sorted(body["groups"].items())],
        "excerpts": {cid: {"as_of": as_of(c), "ref": c["ref"], "link": text_fragment_link(c),
                           "media": {m["src"]: m["choice"] for m in c.get("media", [])}}
                     for cid, c in doc["captures"].items()},
    }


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
    style = head.get("style", "chicago")
    for key, got in derived_views(doc, style).items():
        if key in exp and got != exp[key]:
            fails.append("%s %s, expected %s" % (key, got, exp[key]))
    html_out = render(doc, style)
    for frag in exp.get("html_has", []):
        if frag not in html_out:
            fails.append("HTML lacks %r" % frag)
    for frag in exp.get("html_lacks", []):
        if frag in html_out:
            fails.append("HTML must not contain %r" % frag)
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
        if render(doc2, style) != render(doc, style):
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
    elif cmd == "page":            # test page: both runtime scripts inlined; --style apa|chicago
        here = os.path.dirname(os.path.abspath(__file__))
        scripts = []
        for name in ("ann-focus.js", "cite-popup.js"):
            with open(os.path.join(here, name), encoding="utf-8") as f:
                scripts.append(f.read())
        style = argv[argv.index("--style") + 1] if "--style" in argv else "chicago"
        print(render_page(doc, "\n".join(scripts), style))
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
