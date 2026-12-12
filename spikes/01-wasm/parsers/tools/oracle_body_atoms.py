"""S13: oracle atoms for bare Markdown files (no envelope).

Run: python3 -I tools/oracle_body_atoms.py ../../../planning/design/annotation_ref corpus/math
For each DIR/*.md, parses the whole file as a body part with annref.parse_body()
and writes DIR/*.atoms (KIND START END, byte offsets), the format of oracle_atoms.py.
"""
import importlib.util
import os
import sys

sys.dont_write_bytecode = True  # never write __pycache__ into planning/design

ref_dir, d = sys.argv[1], sys.argv[2]
spec = importlib.util.spec_from_file_location("annref", os.path.join(ref_dir, "annref.py"))
annref = importlib.util.module_from_spec(spec)
spec.loader.exec_module(annref)
for fn in sorted(os.listdir(d)):
    if not fn.endswith(".md"):
        continue
    with open(os.path.join(d, fn), encoding="utf-8") as f:
        s = f.read()
    b = lambda i: len(s[:i].encode("utf-8"))
    with open(os.path.join(d, fn[:-3] + ".atoms"), "w", encoding="utf-8") as f:
        for blk in annref.parse_body(s):
            for a in blk["atoms"]:
                k = a["kind"]
                if k == "math":
                    k = "mathd" if a["display"] else "math"
                f.write(f"{k} {b(a['start'])} {b(a['end'])}\n")
print("ok")
