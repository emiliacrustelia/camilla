"""Writes the conformance runner's self-test fixtures from the reference checker (AN6).

For each case named below (or every valid case with --all), it writes:
  <case>.html        the oracle's article, `annref.render(doc, style)` (what
                     `annref.py render FILE` prints, with the case's style);
  <case>.model.json  the oracle's analysis of the case in the shape of
                     docs/dev/entry-model.md: the model `parse-entry` returns.

The runner's selftest derives every view from these files and compares it with
the case's expectations, read in place. Run from the workspace root:

  python3 -I crates/render-core/tests/conformance/fixtures/oracle_fixtures.py [--all OUT_DIR]

Standard library only. The oracle is imported read-only and never edited.
"""
import json
import os
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", "..", "..", ".."))
REF = os.path.join(ROOT, "planning", "design", "annotation_ref")
sys.dont_write_bytecode = True  # nothing is written under planning/
sys.path.insert(0, REF)
import annref  # noqa: E402

CASES = ["v02_crossing_ab", "v04_cross_bold", "v06_cover_picture", "v16_note_rich_text",
         "v17_escapes", "v18_cover_inline_code", "v22_heading_through_code_block",
         "v24_worked_example_1", "v28_anchor_range", "v29_anchor_block", "v31_transclusion_embed",
         "v15_adjacent_spans", "v41_chicago_adjacent_unchanged", "v43_apa_group_three_annotated",
         "m04_serialize_picture", "v45_reference_text_ids_distinct"]
MARK = {"strong": "bold", "em": "italic"}


def inline_items(atoms, anchors_of):
    items = []
    for a in atoms:
        marks = [MARK[e[0]] for e in a["path"] if e[0] in MARK]
        link = next(({"href": e[2]} for e in a["path"] if e[0] == "a"), None)
        ann, anchors = list(a.get("cover", ())), anchors_of(a)
        k = a["kind"]
        if k in ("text", "soft"):
            item = {"text": a["text"]}
        elif k == "math":
            item = {"type": "math", "tex": a["tex"]}
            if a["display"]:
                item["display"] = True
        elif k == "code":
            item = {"type": "code", "text": a["text"]}
        elif k == "image":
            item = {"type": "image", "src": a["src"], "alt": a["alt"]}
        elif k == "cite":
            item = {"type": "citation", "key": a["src"][5:], "locator": annref.locator(a)}
        elif k == "html":
            item = {"type": "html", "raw": a["text"]}
        else:
            raise SystemExit("no model item for atom kind %r" % k)
        if marks:
            item["marks"] = marks
        if link:
            item["link"] = link
        if k not in ("text", "soft") or ann:
            item["ann"] = ann
        if anchors:
            item["anchors"] = anchors
        prev = items[-1] if items else None
        if "text" in item and "type" not in item and prev is not None and "type" not in prev \
                and {x: y for x, y in prev.items() if x != "text"} == \
                {x: y for x, y in item.items() if x != "text"}:
            prev["text"] += item["text"]
        else:
            items.append(item)
    return items


def block_item(b, anchors_of):
    t, atoms = b["type"], b["atoms"]
    one = atoms[0] if atoms else None
    ann = list(one.get("cover", ())) if one else []
    if t == "para":
        return {"type": "paragraph", "content": inline_items(atoms, anchors_of)}
    if t == "heading":
        return {"type": "heading", "level": b["level"], "content": inline_items(atoms, anchors_of)}
    if t == "figure":
        return {"type": "picture", "src": one["src"], "alt": one["alt"], "ann": ann}
    if t == "mathblock":
        return {"type": "display_math", "tex": one["tex"], "ann": ann}
    if t == "codeblock":
        return {"type": "code_block", "info": one["info"], "text": one["text"], "ann": ann}
    if t == "embed":
        m = annref.TX_DEST.fullmatch(one["src"])
        if m:
            return {"type": "transclusion", "entry": m.group(1), "anchor_ref": m.group(2), "ann": ann}
        return {"type": "excerpt", "capture": one["src"][3:], "ann": ann}
    raise SystemExit("no model block for %r" % t)


def model_of(doc):
    def anchors_for(part):
        ranges = [(xid, x) for xid, x in sorted(doc["anchors"].items())
                  if x["part"] == part and x["kind"] == "range"]
        return lambda a: [xid for xid, x in ranges if x["gs"] <= a["idx"] < x["ge"]]

    parts = doc["parts"]
    body = []
    block_anchor = {x["block"]: xid for xid, x in doc["anchors"].items()
                    if x["kind"] == "block" and x["part"] == "body"}
    for bi, b in enumerate(parts["body"]["blocks"]):
        item = block_item(b, anchors_for("body"))
        if bi in block_anchor:
            item["anchor_block"] = block_anchor[bi]
        body.append(item)
    notes = {nid: inline_items(doc["note_atoms"][nid], lambda a: []) for nid in doc["notes"]}
    return {
        "front_matter": doc["front"],
        "title": inline_items(parts["title"]["atoms"], anchors_for("title")),
        "subtitle": inline_items(parts["subtitle"]["atoms"], anchors_for("subtitle")),
        "body": body,
        "notes": notes,
        "numbers": doc["numbers"],
        "anchors": {xid: {"kind": x["kind"]} for xid, x in sorted(doc["anchors"].items())},
        "references": doc.get("raw", {}).get("references"),
        "excerpts": doc.get("raw", {}).get("excerpts"),
    }


def write(name, out_dir):
    head, sec = annref.read_case(os.path.join(REF, "cases", name + ".case"))
    if head.get("kind") == "model":
        doc = annref.from_model(sec["source"], json.loads(sec["coverage"]))
    else:
        doc = annref.analyse(sec["source"])
    if not doc["ok"]:
        raise SystemExit("%s is not valid" % name)
    with open(os.path.join(out_dir, name + ".html"), "w", encoding="utf-8") as f:
        f.write(annref.render(doc, head.get("style", "chicago")) + "\n")
    with open(os.path.join(out_dir, name + ".model.json"), "w", encoding="utf-8") as f:
        json.dump(model_of(doc), f, ensure_ascii=False, indent=1, sort_keys=True)
        f.write("\n")


def main(argv):
    if len(argv) == 3 and argv[1] == "--all":
        out_dir, names = argv[2], []
        for f in sorted(os.listdir(os.path.join(REF, "cases"))):
            head, sec = annref.read_case(os.path.join(REF, "cases", f))
            if f.endswith(".case") and json.loads(sec["expect"])["valid"]:
                names.append(f[:-5])
    elif len(argv) == 1:
        out_dir, names = os.path.dirname(os.path.abspath(__file__)), CASES
    else:
        print(__doc__)
        return 2
    os.makedirs(out_dir, exist_ok=True)
    for name in names:
        write(name, out_dir)
    print("%d fixtures in %s" % (len(names), out_dir))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
