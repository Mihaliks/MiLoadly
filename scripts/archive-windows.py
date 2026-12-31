# Portable archive with a single verified root directory; no user-state files.
import pathlib, zipfile, sys
root=pathlib.Path('MiLoadly'); assert root.is_dir()
with zipfile.ZipFile(sys.argv[1],'w',compression=zipfile.ZIP_DEFLATED,compresslevel=6) as z:
    for p in sorted(root.rglob('*')):
        if p.is_file(): z.write(p,p.as_posix())
