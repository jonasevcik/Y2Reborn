#!/usr/bin/env python3
"""Pack the speech model of Voice Search into the archive Reborn downloads.

The archive holds one folder, zipa-small-int8/, with model.int8.onnx and tokens.txt unchanged from
sherpa-onnx's ZIPA package and assets/voice/LICENSE-ZIPA.txt as LICENSE (sherpa-onnx's package has
no licence file). Names, times and owners are fixed, so the same inputs give the same bytes.

Usage: make_model.py <extracted sherpa-onnx-zipa-small-crctc-multi-lang-int8-2026-02-12> <output.tar.bz2>
"""
import bz2
import hashlib
import io
import os
import sys
import tarfile

HERE = os.path.dirname(os.path.abspath(__file__))
LICENSE = os.path.join(HERE, '..', '..', 'assets', 'voice', 'LICENSE-ZIPA.txt')
INSIDE = 'zipa-small-int8'
# The sherpa-onnx package's files, as checked on 2026-12-16.
EXPECTED = {
    'model.int8.onnx': 'd22fa851fccab37d19dd04f3adf40bbccd984cba66efffbe1d29c431ce24e61a',
    'tokens.txt': 'f8e042a0c9130532b22d03ec7cae2f75a23fbec70c450c31a8efb51787b2b8fe',
}
MTIME = 1797379200  # 2026-12-16 00:00 UTC


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def main():
    source, target = sys.argv[1], sys.argv[2]
    files = []
    for name, expected in EXPECTED.items():
        with open(os.path.join(source, name), 'rb') as f:
            data = f.read()
        if sha256(data) != expected:
            sys.exit(f'{name}: not the file that was checked')
        files.append((name, data))
    with open(LICENSE, 'rb') as f:
        files.append(('LICENSE', f.read()))
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode='w', format=tarfile.USTAR_FORMAT) as tar:
        folder = tarfile.TarInfo(INSIDE)
        folder.type, folder.mode, folder.mtime = tarfile.DIRTYPE, 0o755, MTIME
        tar.addfile(folder)
        for name, data in files:
            info = tarfile.TarInfo(f'{INSIDE}/{name}')
            info.size, info.mode, info.mtime = len(data), 0o644, MTIME
            tar.addfile(info, io.BytesIO(data))
    packed = bz2.compress(raw.getvalue(), compresslevel=9)
    with open(target, 'wb') as f:
        f.write(packed)
    print(f'{target}: {len(packed)} bytes, sha256 {sha256(packed)}')
    for name, data in files:
        print(f'  {name}: {len(data)} bytes, sha256 {sha256(data)}')


if __name__ == '__main__':
    main()
