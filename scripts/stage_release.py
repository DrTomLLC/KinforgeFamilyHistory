"""Stage a previously qualified Kinforge Windows release, without installing it.

Only use an approved private NAS root. No authentication, credentials, live
library access, execution of binaries, or deletion of published releases.
"""
from __future__ import annotations

import argparse
import contextlib
import hashlib
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import zipfile

FILES = ('VERSION.txt', 'SHA256SUMS.txt', 'QUALIFICATION.txt',
         'kinforge.exe', 'kinforge-desktop.exe', 'private-qualification.zip')
INVENTORY = 'PACKAGE-SHA256SUMS.txt'
GIB = 1024 ** 3
CHUNK = 1024 ** 2

class StageError(RuntimeError):
    pass


def ordinary(path: Path, directory: bool = False) -> None:
    s = path.lstat()
    check = stat.S_ISDIR if directory else stat.S_ISREG
    if not check(s.st_mode) or getattr(s, 'st_file_attributes', 0) & 0x400:
        raise StageError(f'Unexpected file type or reparse point: {path.name}')
    if not directory and s.st_nlink != 1:
        raise StageError(f'Unexpected hard-linked file: {path.name}')


def exists(path: Path) -> bool:
    # Unlike Path.exists, detect dangling symlinks as conflicts.
    return os.path.lexists(path)


def digest(stream) -> str:
    h = hashlib.sha256()
    for chunk in iter(lambda: stream.read(CHUNK), b''):
        h.update(chunk)
    return h.hexdigest()


def hash_file(path: Path) -> str:
    ordinary(path)
    with path.open('rb') as stream:
        return digest(stream)


def read_text(path: Path, limit: int = CHUNK) -> str:
    ordinary(path)
    with path.open('rb') as stream:
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise StageError(f'Oversized metadata: {path.name}')
    return raw.decode('utf-8-sig')


def parse_manifest(text: str) -> dict[str, str]:
    entries = {}
    for line in text.splitlines():
        match = re.fullmatch(r'([0-9a-fA-F]{64})  ([^\r\n]+)', line)
        if not match:
            raise StageError('Invalid checksum manifest entry')
        value, name = match.groups()
        if name in entries:
            raise StageError('Duplicate manifest entry')
        entries[name] = value.lower()
    return entries


def check_archive(path: Path, byte_budget: int) -> None:
    """Inspect every archived member without extracting or displaying evidence."""
    with zipfile.ZipFile(path) as archive:
        items = archive.infolist()
        names = [item.filename for item in items]
        if len(names) != len(set(n.casefold() for n in names)):
            raise StageError('Duplicate or case-colliding archive member')
        if sum(item.file_size for item in items) > byte_budget:
            raise StageError('Evidence archive exceeds uncompressed byte budget')
        # Require a single portable spelling for each directory and file.
        # A valid ZIP may otherwise represent two incompatible Windows paths.
        paths: dict[tuple[int, str], tuple[str, bool, int]] = {}
        for item in items:
            name = item.filename
            parts = name.split('/')
            mode = item.external_attr >> 16
            if (item.orig_filename != name or item.is_dir()
                    or stat.S_ISLNK(mode) or item.flag_bits & 1):
                raise StageError('Unsafe or unsupported evidence archive member')
            for part in parts:
                stem = part.split('.', 1)[0].rstrip(' ').upper()
                if (not part or part.endswith((' ', '.'))
                        or any(ord(c) < 32 or c in '<>:"\\|?*' for c in part)
                        or stem in ('CON', 'PRN', 'AUX', 'NUL', 'CONIN$', 'CONOUT$')
                        or re.fullmatch(r'(COM|LPT)[1-9\u00b9\u00b2\u00b3]', stem)):
                    raise StageError('Nonportable evidence archive member')
            parent = 0
            for i, part in enumerate(parts):
                key = (parent, part.casefold())
                is_file = i == len(parts) - 1
                existing = paths.get(key)
                if existing is None:
                    existing = (part, is_file, len(paths) + 1)
                    paths[key] = existing
                elif existing[:2] != (part, is_file):
                    raise StageError('Conflicting evidence archive paths')
                parent = existing[2]
        info = archive.getinfo('SHA256SUMS.txt')
        if info.file_size > CHUNK:
            raise StageError('Oversized evidence manifest')
        manifest = parse_manifest(archive.read(info).decode('utf-8-sig'))
        if not manifest or set(manifest) != set(names) - {'SHA256SUMS.txt'}:
            raise StageError('Incomplete evidence manifest')
        for name, expected in manifest.items():
            with archive.open(name) as stream:
                if digest(stream) != expected:
                    raise StageError('Evidence member checksum mismatch')


def package_info(package: Path, byte_budget: int) -> tuple[str, dict[str, str]]:
    ordinary(package, True)
    if {p.name for p in package.iterdir()} != set(FILES):
        raise StageError('Unexpected source package file set')
    for name in FILES:
        ordinary(package / name)
    if sum((package / name).stat().st_size for name in FILES) > byte_budget:
        raise StageError('Package exceeds staging byte budget')
    commit = read_text(package / 'VERSION.txt').strip()
    if not re.fullmatch(r'[a-f0-9]{40}', commit):
        raise StageError('Invalid full source commit identifier')
    hashes = {name: hash_file(package / name) for name in FILES}
    binaries = parse_manifest(read_text(package / 'SHA256SUMS.txt'))
    if binaries != {name: hashes[name] for name in ('kinforge.exe', 'kinforge-desktop.exe')}:
        raise StageError('Executable checksum mismatch')
    receipt = read_text(package / 'QUALIFICATION.txt')
    header = receipt.replace('\r\n', '\n').split('\n\n', 1)[0].splitlines()
    if (len(header) != 5 or header[0] != 'Kinforge-Qualification-Receipt: 2'
            or header[1] != f'Commit: {commit}'):
        raise StageError('Missing version-2 qualification receipt or commit mismatch')
    qualified = parse_manifest('\n'.join(header[2:]))
    expected = {name: hashes[name] for name in
                ('kinforge.exe', 'kinforge-desktop.exe', 'private-qualification.zip')}
    if qualified != expected:
        raise StageError('Qualification receipt does not bind exact binaries and evidence')
    check_archive(package / 'private-qualification.zip', byte_budget)
    return commit, hashes


@contextlib.contextmanager
def lease(path: Path):
    """Cooperating stagers share an OS file lock; never remove the lock file."""
    if exists(path):
        ordinary(path)
    flags = os.O_CREAT | os.O_RDWR | getattr(os, 'O_NOFOLLOW', 0) | getattr(os, 'O_BINARY', 0)
    fd = os.open(path, flags, 0o600)
    with os.fdopen(fd, 'r+b', buffering=0) as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise StageError('Invalid lease file')
        if os.name == 'nt':
            import msvcrt
            stream.seek(0)
            msvcrt.locking(stream.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(stream.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
        try:
            yield
        finally:
            if os.name == 'nt':
                stream.seek(0)
                msvcrt.locking(stream.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                fcntl.flock(stream.fileno(), fcntl.LOCK_UN)


def sync_dir(path: Path) -> None:
    # Windows directory durability must be separately qualified on real SMB.
    if os.name != 'nt':
        fd = os.open(path, os.O_RDONLY | getattr(os, 'O_DIRECTORY', 0))
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def write_new(path: Path, data: bytes) -> None:
    with path.open('xb') as stream:
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def inventory(hashes: dict[str, str]) -> bytes:
    return ''.join(f'{hashes[name]}  {name}\n' for name in sorted(hashes)).encode('ascii')


def verify_dir(path: Path, hashes: dict[str, str], *, complete: bool) -> None:
    ordinary(path, True)
    present = {p.name for p in path.iterdir()}
    allowed = set(FILES) | {INVENTORY}
    partials = {name + '.part' for name in FILES}
    permitted = allowed if complete else allowed | partials
    if not present <= permitted or INVENTORY not in present:
        raise StageError('Unknown, incomplete or interrupted package contents; preserve for review')
    ordinary(path / INVENTORY)
    if (path / INVENTORY).stat().st_size != len(inventory(hashes)):
        raise StageError('Package inventory differs from source')
    if (path / INVENTORY).read_bytes() != inventory(hashes):
        raise StageError('Package inventory differs from source')
    if complete and present != allowed:
        raise StageError('Incomplete staged release')
    for name in present & partials:
        ordinary(path / name)
        if name.removesuffix('.part') in present:
            raise StageError('Complete and partial file coexist; preserve for review')
    for name in present & set(FILES):
        if hash_file(path / name) != hashes[name]:
            raise StageError(f'Staged checksum mismatch: {name}')


BUDGET_LEASE = '.staging-budget.stage-lock'


def staging_bytes(root: Path) -> int:
    """Logical byte occupancy, including legacy, partial and unknown packages.

    Do not follow links or ignore unrecognized files. Fail closed rather than
    reporting false headroom when a directory cannot be safely inspected.
    """
    total = 0
    pending = [root]
    while pending:
        directory = pending.pop()
        ordinary(directory, True)
        for entry in directory.iterdir():
            info = entry.lstat()
            if stat.S_ISDIR(info.st_mode):
                ordinary(entry, True)
                pending.append(entry)
            else:
                ordinary(entry)
                total += info.st_size
    return total


def stage(package: Path, root: Path, *, byte_budget: int = GIB,
          total_budget: int = GIB,
          reserve: int = 25 * GIB) -> tuple[str, Path]:
    """Return staged/already-verified; fail closed on a conflicting package.

    A crash preserves a .part. Resume only a matching source prefix;
    conflicting partials remain untouched for explicit review.
    Root must be private and controlled by the cooperating stagers.
    """
    ordinary(root, True)
    ordinary(package, True)
    package, root = package.resolve(), root.resolve()
    if package == root or package.is_relative_to(root) or root.is_relative_to(package):
        raise StageError('Source and staging root must be independent')
    commit, hashes = package_info(package, byte_budget)
    name = f'{commit[:7]}-windows-x64'
    final, pending = root / name, root / (name + '.pending')
    # All cooperating publishers take the same budget lease first. Per-release
    # leases remain in place for compatibility with previous staging helpers.
    with lease(root / BUDGET_LEASE), lease(root / (name + '.stage-lock')):
        if exists(final):
            verify_dir(final, hashes, complete=True)
            if exists(pending):
                raise StageError('Completed and pending releases coexist; reconcile manually')
            return 'already verified', final
        if shutil.disk_usage(package).free < reserve:
            raise StageError('Source staging reserve unavailable (not proof of disk exhaustion)')
        pending_exists = exists(pending)
        if pending_exists:
            verify_dir(pending, hashes, complete=False)
        missing = [name for name in FILES if not exists(pending / name)]
        remaining = 0 if pending_exists else len(inventory(hashes))
        for name in missing:
            size = (package / name).stat().st_size
            part = pending / (name + '.part')
            offset = part.stat().st_size if exists(part) else 0
            if offset > size:
                raise StageError(f'Partial file larger than source: {name}')
            remaining += size - offset
        occupied = staging_bytes(root)
        if occupied + remaining > total_budget:
            raise StageError('Aggregate staging byte budget exceeded; reconcile retention before retrying')
        if shutil.disk_usage(root).free < remaining:
            raise StageError('Destination space insufficient for remaining files')
        if not pending_exists:
            pending.mkdir(mode=0o700)
            write_new(pending / INVENTORY, inventory(hashes))
            sync_dir(pending)
        for name in missing:
            source, dest = package / name, pending / name
            part = pending / (name + '.part')
            ordinary(source)
            # Never overwrite a transfer or release file. Check the entire existing
            # prefix against source before appending, under the cooperating lease.
            if exists(part):
                ordinary(part)
                mode = 'r+b'
            else:
                mode = 'x+b'
            with source.open('rb') as inp, part.open(mode) as out:
                size = os.fstat(inp.fileno()).st_size
                offset = os.fstat(out.fileno()).st_size
                if offset > size:
                    raise StageError(f'Partial file larger than source: {name}')
                left = offset
                while left:
                    n = min(CHUNK, left)
                    actual, expected = out.read(n), inp.read(n)
                    if len(actual) != n or actual != expected:
                        raise StageError(f'Partial prefix mismatch: {name}')
                    left -= n
                left = size - offset
                while left:
                    chunk = inp.read(min(CHUNK, left))
                    if not chunk:
                        raise StageError(f'Source shortened during transfer: {name}')
                    out.write(chunk)
                    left -= len(chunk)
                if inp.read(1):
                    raise StageError(f'Source grew during transfer: {name}')
                out.flush()
                os.fsync(out.fileno())
            if hash_file(part) != hashes[name]:
                raise StageError(f'Transfer checksum mismatch: {name}')
            if exists(dest):
                raise StageError('Destination appeared concurrently')
            part.rename(dest)
            sync_dir(pending)
        verify_dir(pending, hashes, complete=True)
        # Detect unexpected external growth before publication as well. The
        # lease only serializes cooperating writers, not arbitrary SMB clients.
        if staging_bytes(root) > total_budget:
            raise StageError('Aggregate staging byte budget exceeded before publication; preserve pending package')
        if exists(final):
            raise StageError('Completed release appeared concurrently')
        pending.rename(final)
        sync_dir(root)
        verify_dir(final, hashes, complete=True)
        return 'staged and verified', final


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path)
    parser.add_argument('private_staging_root', type=Path)
    args = parser.parse_args()
    try:
        result, path = stage(args.package, args.private_staging_root)
        print(f'{result}: {path.name}')
        return 0
    except (OSError, ValueError, RuntimeError, KeyError, zipfile.BadZipFile) as exc:
        print(f'Staging refused: {exc}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
