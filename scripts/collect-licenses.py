# SPDX and complete license notices from Cargo metadata; build tooling only.
import json, sys, pathlib, shutil, re
out=pathlib.Path(sys.argv[1]); out.mkdir(parents=True,exist_ok=True)
for p in json.load(sys.stdin)['packages']:
    if not p.get('source'): continue
    name=f"{p['name']}-{p['version']}"; d=out/name; d.mkdir(exist_ok=True)
    (d/'SPDX.txt').write_text(f"{name}\nLicense: {p.get('license') or 'See accompanying files'}\nSource: {p.get('source')}\nRepository: {p.get('repository') or ''}\n",encoding='utf-8')
    root=pathlib.Path(p['manifest_path']).parent
    files=[f for f in root.iterdir() if f.is_file() and re.match(r'(?i)^(license|copying|notice|copyright)([-_.].*)?$',f.name)]
    if p.get('license_file') and (root/p['license_file']).is_file(): files.append(root/p['license_file'])
    for f in files: shutil.copyfile(f,d/f.name)
