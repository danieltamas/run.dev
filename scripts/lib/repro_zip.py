"""Zip a folder reproducibly: sorted entries, one fixed date, only the exec bit kept, no extended attributes.

usage: repro_zip.py <parent> <folder name> <out.zip>
"""
import os
import stat
import sys
import zipfile

FIXED_DATE = (2020, 1, 1, 0, 0, 0)


def entry(name, mode):
    info = zipfile.ZipInfo(name, FIXED_DATE)
    info.create_system = 3  # Unix, so the mode below is honoured on extract
    info.external_attr = mode << 16
    return info


def main(parent, folder, out):
    paths = []
    for root, dirs, files in os.walk(os.path.join(parent, folder)):
        dirs.sort()
        for name in dirs + sorted(files):
            paths.append(os.path.join(root, name))
    paths.sort(key=lambda p: os.path.relpath(p, parent))
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
        archive.writestr(entry(folder + "/", stat.S_IFDIR | 0o755), b"")
        for path in paths:
            name = os.path.relpath(path, parent)
            if os.path.islink(path):
                archive.writestr(entry(name, stat.S_IFLNK | 0o755), os.readlink(path))
            elif os.path.isdir(path):
                archive.writestr(entry(name + "/", stat.S_IFDIR | 0o755), b"")
            else:
                executable = os.stat(path).st_mode & 0o111
                info = entry(name, stat.S_IFREG | (0o755 if executable else 0o644))
                info.compress_type = zipfile.ZIP_DEFLATED
                with open(path, "rb") as source:
                    archive.writestr(info, source.read())


if __name__ == "__main__":
    main(*sys.argv[1:4])
