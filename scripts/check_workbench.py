#!/usr/bin/env python3
"""Static checks for plugin/web/workbench.html (syntax + referenced element ids)."""
import re
import subprocess
import sys
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
html_path = here.parent / "plugin" / "web" / "workbench.html"
text = html_path.read_text(encoding="utf-8")

ids = set(re.findall(r'\bid="([^"]+)"', text))
scripts = re.findall(r"<script(?:\s[^>]*)?>(.*?)</script>", text, re.S)
inline = [s for s in scripts if s.strip()]
if not inline:
    print("no inline script found")
    sys.exit(1)
js = "\n".join(inline)
referenced = set(re.findall(r'\$\("([A-Za-z0-9_-]+)"\)', js))
missing = sorted(referenced - ids)
print(f"workbench.html: {len(ids)} ids, script {len(js)} chars, missing ids: {missing}")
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
