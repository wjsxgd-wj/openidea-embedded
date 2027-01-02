#!/usr/bin/env python3
"""Static checks for plugin/web/workbench.html (syntax + referenced element ids)."""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
html_path = here.parent / "plugin" / "web" / "workbench.html"
web_dir = html_path.parent
text = html_path.read_text(encoding="utf-8")

ids = set(re.findall(r'\bid="([^"]+)"', text))
scripts = re.findall(r"<script(?:\s[^>]*)?>(.*?)</script>", text, re.S)
inline = [s for s in scripts if s.strip()]
linked = []
for src in re.findall(r'<script\b[^>]*\bsrc="([^"]+)"', text):
    if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", src):
        continue
    path = (web_dir / src).resolve()
    if not path.is_file():
        print(f"missing linked script: {src}")
        sys.exit(1)
    linked.append(path)
if not inline and not linked:
    print("no workbench script found")
    sys.exit(1)
js = "\n".join(inline + [path.read_text(encoding="utf-8") for path in linked])
referenced = set(re.findall(r'\$\("([A-Za-z0-9_-]+)"\)', js))
missing = sorted(referenced - ids)
print(f"workbench.html: {len(ids)} ids, {len(inline)} inline + {len(linked)} linked script(s), {len(js)} chars, missing ids: {missing}")
if missing:
    sys.exit(1)

with tempfile.TemporaryDirectory() as tmp:
    out = Path(tmp) / "workbench-inline.js"
    out.write_text(js, encoding="utf-8")
    try:
        result = subprocess.run(["node", "--check", str(out)], capture_output=True, text=True)
    except FileNotFoundError:
        print("node not found; skipped node --check")
    else:
        if result.returncode != 0:
            print(result.stderr)
            sys.exit(result.returncode)
        print("node --check: ok")
