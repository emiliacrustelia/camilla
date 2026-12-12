"""S13: dump the oracle's content atoms (spec 1.7) as byte ranges.

Run: python3 -I tools/oracle_atoms.py ../../../planning/design/annotation_ref corpus/oracle
For every .case source and every examples/*.md, writes per span part (title, subtitle, body):
  <name>.<part>.md     the part's clean text (after L2 marker removal)
  <name>.<part>.atoms  one line per atom: KIND START END (byte offsets into the clean text)
Uses annref.load_parts() unchanged (the oracle, spec 5), imported by path.
"""
import importlib.util
import os
import sys

sys.dont_write_bytecode = True  # never write __pycache__ into planning/design

ref_dir, out_dir = sys.argv[1], sys.argv[2]
spec = importlib.util.spec_from_file_location("annref", os.path.join(ref_dir, "annref.py"))
annref = importlib.util.module_from_spec(spec)
spec.loader.exec_module(annref)
os.makedirs(out_dir, exist_ok=True)


def kind(a):
    k = a["kind"]
    if k == "math":
        return "mathd" if a["display"] else "math"
    return k


def dump(name, src):
    diags = []
    doc = annref.load_parts(src, diags)
    if doc is None:
        return 0
    n = 0
    for part in annref.SPAN_PARTS:
        p = doc["parts"][part]
        clean = p["clean"]
        if not clean.strip():
            continue
        b = lambda i: len(clean[:i].encode("utf-8"))
        with open(os.path.join(out_dir, f"{name}.{part}.md"), "w", encoding="utf-8") as f:
            f.write(clean)
        with open(os.path.join(out_dir, f"{name}.{part}.atoms"), "w", encoding="utf-8") as f:
            for a in p["atoms"]:
                f.write(f"{kind(a)} {b(a['start'])} {b(a['end'])}\n")
        n += 1
    return n


total = 0
cases = os.path.join(ref_dir, "cases")
for fn in sorted(os.listdir(cases)):
    _head, sec = annref.read_case(os.path.join(cases, fn))
    if "source" in sec:
        total += dump(fn[:-5], sec["source"])
ex = os.path.join(ref_dir, "examples")
for fn in sorted(os.listdir(ex)):
    with open(os.path.join(ex, fn), encoding="utf-8") as f:
        total += dump(fn[:-3], f.read())
print(f"wrote {total} parts to {out_dir}")
