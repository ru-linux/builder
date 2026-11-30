#!/usr/bin/env python3
"""Provision an explicitly test-only rootfs from host tools. Production must use an apk bootstrap root.

No network, root, package manager, or mount is used by this fixture helper.
Usage: prepare-test-rootfs.py ROOT --clang PATH --lld PATH --resources DIR
"""
import argparse
import glob
from pathlib import Path
import re
import shutil
import subprocess

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('root', type=Path)
p.add_argument('--clang', required=True, type=Path)
p.add_argument('--lld', required=True, type=Path)
p.add_argument('--resources', required=True, type=Path)
a = p.parse_args()
root = a.root.resolve()
if root == Path('/') or root.exists():
    p.error('root must be a new, disposable directory')
root.mkdir(parents=True)

def copy(source, destination=None):
    source = Path(source)
    target = root / (str(destination or source).lstrip('/'))
    target.parent.mkdir(parents=True, exist_ok=True)
    if source.is_dir():
        shutil.copytree(source, target, symlinks=True, dirs_exist_ok=True)
    else:
        shutil.copy2(source.resolve(), target)

def binary(source, dest=None):
    source = Path(source).resolve()
    copy(source, dest)
    result = subprocess.run(['ldd', str(source)], text=True, capture_output=True)
    for library in re.findall(r'(?:=>\s*)?(/[^\s()]+)', result.stdout):
        copy(library)
        if not library.startswith(('/lib/', '/usr/lib/', '/lib64/')):
            copy(library, '/usr/lib/' + Path(library).name)

for name in ['sh', 'mkdir', 'cp', 'rm', 'tar', 'patch', 'touch', 'cat']:
    binary(shutil.which(name), '/bin/' + name)
binary(a.clang, '/usr/bin/clang')
binary(a.lld, '/usr/bin/ld.lld')
# NPM toolchain headers are placed at Clang's standard relative resource path.
version = subprocess.check_output([str(a.clang), '-dumpversion'], text=True).strip().split('.')[0]
copy(a.resources / 'include', f'/usr/lib/clang/{version}/include')
copy('/usr/include')
# Compiler startup objects, linker scripts and development libraries for the C test.
for path in glob.glob('/usr/lib/gcc/x86_64-linux-gnu/*'):
    copy(path)
for name in ['crt1.o', 'Scrt1.o', 'crti.o', 'crtn.o', 'libc.so', 'libc_nonshared.a', 'libgcc_s.so.1', 'libc.so.6']:
    path = Path('/usr/lib/x86_64-linux-gnu') / name
    if path.exists():
        copy(path)
for directory in ['build', 'files', 'patches', 'tmp', 'proc', 'dev', 'etc', 'usr/bin']:
    (root / directory).mkdir(parents=True, exist_ok=True)
for name in ['null', 'zero', 'random', 'urandom']:
    (root / 'dev' / name).touch()
(root / 'etc' / 'passwd').write_text('root:x:0:0:root:/tmp:/bin/sh\n')
(root / 'etc' / 'group').write_text('root:x:0:\n')
(root / '.test-rootfs').write_text('Host-derived C integration fixture, not a production bootstrap.\n')
print(root)
