#!/usr/bin/env python3
"""Collect dependency license/NOTICE texts from the locked Cargo source tree."""
import json
import os
from pathlib import Path
import subprocess
import sys

repo = Path(__file__).resolve().parents[1]
output = Path(sys.argv[1]) if len(sys.argv) > 1 else repo / 'target/installer/THIRD_PARTY_LICENSES.txt'
cargo = os.environ.get('CARGO', 'cargo')
metadata = json.loads(subprocess.check_output([cargo, 'metadata', '--locked', '--format-version', '1'], cwd=repo))
parts = ['Third-party license texts for Didi\'s Scientific IMC Suite\nGenerated from Cargo.lock.\n']
for package in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
    if package.get('source') is None:
        continue
    root = Path(package['manifest_path']).parent
    licenses = []
    # Native source crates include additional LICENSE and COPYING files below lib/.
    for path in sorted(root.rglob('*')):
        if path.is_file() and (path.name.upper().startswith(('LICENSE', 'COPYING', 'NOTICE')) or path.name.upper() == 'COPYRIGHT'):
            if path.stat().st_size > 1_000_000:
                continue
            licenses.append((path.relative_to(root), path.read_text(errors='replace')))
    parts.append(f'\n{"=" * 78}\n{package["name"]} {package["version"]}\nSPDX: {package.get("license") or "See package source"}\nSource: {package.get("repository") or package["source"]}\n')
    for name, text in licenses:
        parts.append(f'\n--- {name} ---\n{text}\n')
output.parent.mkdir(parents=True, exist_ok=True)
output.write_text(''.join(parts), encoding='utf-8')
print(output)
