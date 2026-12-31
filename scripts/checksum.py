import sys, pathlib, hashlib
p=pathlib.Path(sys.argv[1])
with p.open('rb') as f: digest=hashlib.file_digest(f,'sha256').hexdigest()
p.with_name(p.name+'.sha256').write_text(f'{digest}  {p.name}\n',encoding='utf-8')
