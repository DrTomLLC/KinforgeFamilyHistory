"""Synthetic-only release staging tests. No network or real genealogy data."""
import hashlib
import os
import subprocess
import sys
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import stage_release as s

COMMIT = 'a' * 40


class StageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name).resolve()
        self.source = self.base / 'source'
        self.root = self.base / 'stage'
        self.source.mkdir()
        self.root.mkdir()
        (self.source / 'VERSION.txt').write_text(COMMIT + '\n')
        for name in ('kinforge.exe', 'kinforge-desktop.exe'):
            (self.source / name).write_bytes(('synthetic ' + name).encode())
        self.bind_binaries()
        self.archive()
        self.pending = self.root / 'aaaaaaa-windows-x64.pending'
        self.final = self.root / 'aaaaaaa-windows-x64'

    def bind_binaries(self):
        (self.source / 'SHA256SUMS.txt').write_text(''.join(
            f'{s.hash_file(self.source / n)}  {n}\n'
            for n in ('kinforge.exe', 'kinforge-desktop.exe')))

    def bind_receipt(self):
        names = ('kinforge.exe', 'kinforge-desktop.exe', 'private-qualification.zip')
        commit = (self.source / 'VERSION.txt').read_text().strip()
        (self.source / 'QUALIFICATION.txt').write_text(
            f'Kinforge-Qualification-Receipt: 2\nCommit: {commit}\n'
            + ''.join(f'{s.hash_file(self.source / n)}  {n}\n' for n in names)
            + '\nSynthetic qualification only\n')

    def archive(self, member='900/result.txt', bad_hash=False, duplicate=False):
        data = b'SYNTHETIC QA ONLY\n'
        h = hashlib.sha256(data).hexdigest() if not bad_hash else '0' * 64
        file = self.source / 'private-qualification.zip'
        with zipfile.ZipFile(file, 'w') as z:
            z.writestr(member, data)
            if duplicate:
                z.writestr(member.upper(), data)
            z.writestr('SHA256SUMS.txt', f'{h}  {member}\n')
        self.bind_receipt()

    def run_stage(self, **kwargs):
        return s.stage(self.source, self.root, reserve=0, **kwargs)

    def start_pending(self):
        _, hashes = s.package_info(self.source, s.GIB)
        self.pending.mkdir()
        (self.pending / s.INVENTORY).write_bytes(s.inventory(hashes))
        return hashes

    def test_stage_then_idempotent_verify(self):
        self.assertEqual(self.run_stage(), ('staged and verified', self.final))
        self.assertFalse(self.pending.exists())
        self.assertEqual(self.run_stage(), ('already verified', self.final))
        self.assertEqual(len(list(self.final.iterdir())), 7)

    def test_resume_verified_partial(self):
        self.start_pending()
        dest = self.pending / 'kinforge.exe'
        dest.write_bytes((self.source / dest.name).read_bytes())
        previous = dest.stat().st_mtime_ns
        self.run_stage()
        self.assertEqual((self.final / dest.name).stat().st_mtime_ns, previous)

    def test_stale_receipt_rejects_repacked_binary(self):
        (self.source / 'kinforge.exe').write_bytes(b'new unqualified binary')
        self.bind_binaries()
        with self.assertRaises(s.StageError):
            self.run_stage()
        self.assertEqual(list(self.root.iterdir()), [])

    def test_legacy_receipt_with_correct_archive_hash_rejected(self):
        archive = self.source / 'private-qualification.zip'
        (self.source / 'QUALIFICATION.txt').write_text(
            'Archive SHA256 ' + s.hash_file(archive))
        with self.assertRaises(s.StageError):
            self.run_stage()
        self.assertEqual(list(self.root.iterdir()), [])

    def test_stale_receipt_rejects_repacked_desktop(self):
        (self.source / 'kinforge-desktop.exe').write_bytes(b'new desktop')
        self.bind_binaries()
        with self.assertRaises(s.StageError):
            self.run_stage()
        self.assertEqual(list(self.root.iterdir()), [])

    def test_stale_receipt_rejects_different_commit(self):
        (self.source / 'VERSION.txt').write_text('b' * 40 + '\n')
        with self.assertRaises(s.StageError):
            self.run_stage()
        self.assertEqual(list(self.root.iterdir()), [])

    def test_corrupt_source(self):
        (self.source / 'kinforge.exe').write_bytes(b'wrong')
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertEqual(list(self.root.iterdir()), [])

    def test_corrupt_evidence_even_if_receipt_rebound(self):
        self.archive(bad_hash=True)
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertFalse(self.final.exists())

    def test_traversal_member_rejected(self):
        self.archive('../outside.txt')
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertFalse(self.final.exists())

    def test_duplicate_archive_member_rejected(self):
        self.archive(duplicate=True)
        with self.assertRaises(s.StageError): self.run_stage()

    def test_nonportable_archive_members_rejected(self):
        for i, member in enumerate(("nested//result.txt", "nested./result.txt",
                                    "nested /result.txt", "CON.txt", "nested/NUL.log",
                                    "nested/bad?.txt", "nested/COM1.txt",
                                    "nested/LPT\u00b2.txt", "nested/bad\x01.txt")):
            with self.subTest(member=member):
                root = self.base / f"nonportable-{i}"
                root.mkdir()
                self.archive(member)
                with self.assertRaises(s.StageError):
                    s.stage(self.source, root, reserve=0)
                self.assertEqual(list(root.iterdir()), [])

    def test_archive_file_directory_collision_rejected(self):
        for i, members in enumerate((("report", "report/result.txt"),
                                     ("Report", "report/result.txt"),
                                     ("report/result.txt", "report"),
                                     ("Report/a.txt", "report/b.txt"))):
            with self.subTest(members=members):
                file = self.source / "private-qualification.zip"
                data = b"SYNTHETIC QA ONLY"
                digest = hashlib.sha256(data).hexdigest()
                with zipfile.ZipFile(file, "w") as z:
                    for member in members:
                        z.writestr(member, data)
                    z.writestr("SHA256SUMS.txt", "".join(
                        f"{digest}  {member}\n" for member in members))
                self.bind_receipt()
                root = self.base / f"collision-{i}"
                root.mkdir()
                with self.assertRaises(s.StageError):
                    s.stage(self.source, root, reserve=0)
                self.assertEqual(list(root.iterdir()), [])

    def test_nested_archive_siblings_stage_and_verify(self):
        file = self.source / "private-qualification.zip"
        members = ("report/a.txt", "report/b.txt", "report/nested/c.txt")
        data = b"SYNTHETIC QA ONLY"
        digest = hashlib.sha256(data).hexdigest()
        with zipfile.ZipFile(file, "w") as z:
            for member in members:
                z.writestr(member, data)
            z.writestr("SHA256SUMS.txt", "".join(
                f"{digest}  {member}\n" for member in members))
        self.bind_receipt()
        self.assertEqual(self.run_stage(), ("staged and verified", self.final))
        self.assertEqual(self.run_stage(), ("already verified", self.final))

    def test_existing_release_never_overwritten(self):
        self.run_stage()
        before = (self.final / 'kinforge.exe').read_bytes()
        (self.source / 'kinforge.exe').write_bytes(b'another executable')
        self.bind_binaries()
        self.bind_receipt()
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertEqual((self.final / 'kinforge.exe').read_bytes(), before)

    def test_corrupt_pending_preserved(self):
        self.start_pending()
        dest = self.pending / 'kinforge.exe'
        dest.write_bytes(b'corrupt')
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertEqual(dest.read_bytes(), b'corrupt')
        self.assertFalse(self.final.exists())

    def test_interrupted_part_preserved(self):
        self.start_pending()
        part = self.pending / 'kinforge.exe.part'
        part.write_bytes(b'incomplete')
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertEqual(part.read_bytes(), b'incomplete')

    def test_matching_partial_resumes(self):
        self.start_pending()
        original = (self.source / 'kinforge.exe').read_bytes()
        part = self.pending / 'kinforge.exe.part'
        part.write_bytes(original[:5])
        self.run_stage()
        self.assertEqual((self.final / 'kinforge.exe').read_bytes(), original)
        self.assertFalse((self.final / part.name).exists())

    def test_complete_part_promotes(self):
        self.start_pending()
        data = (self.source / 'kinforge.exe').read_bytes()
        (self.pending / 'kinforge.exe.part').write_bytes(data)
        self.run_stage()
        self.assertEqual((self.final / 'kinforge.exe').read_bytes(), data)

    def test_copy_failure_never_promotes_pending(self):
        original_hash = s.hash_file
        def disconnect(path):
            if path.name == 'VERSION.txt.part':
                raise OSError('simulated disconnect before promotion')
            return original_hash(path)
        with patch.object(s, 'hash_file', side_effect=disconnect):
            with self.assertRaises(OSError): self.run_stage()
        self.assertFalse(self.final.exists())
        self.assertTrue(self.pending.exists())
        self.assertTrue((self.pending / 'VERSION.txt.part').exists())
        self.assertEqual(self.run_stage()[0], 'staged and verified')

    def test_wrong_receipt(self):
        (self.source / 'QUALIFICATION.txt').write_text('unbound')
        with self.assertRaises(s.StageError): self.run_stage()

    def test_unknown_source_file_rejected(self):
        (self.source / 'private.db').write_bytes(b'synthetic')
        with self.assertRaises(s.StageError): self.run_stage()

    def test_budget_refusal(self):
        with self.assertRaises(s.StageError): self.run_stage(byte_budget=1)
        self.assertEqual(list(self.root.iterdir()), [])

    def final_package_bytes(self):
        _, hashes = s.package_info(self.source, s.GIB)
        return sum((self.source / n).stat().st_size for n in s.FILES) + len(s.inventory(hashes))

    def test_aggregate_budget_counts_legacy_and_unknown_files(self):
        legacy = self.root / 'legacy' / 'nested'
        legacy.mkdir(parents=True)
        (legacy / 'old.bin').write_bytes(b'x' * 100)
        (self.root / 'unknown.part').write_bytes(b'y' * 20)
        limit = self.final_package_bytes() + 119
        with self.assertRaisesRegex(s.StageError, 'Aggregate staging'):
            self.run_stage(total_budget=limit)
        self.assertFalse(self.pending.exists())
        self.assertFalse(self.final.exists())
        self.assertEqual((legacy / 'old.bin').read_bytes(), b'x' * 100)
        self.assertEqual(self.run_stage(total_budget=limit + 1)[0], 'staged and verified')
        self.assertEqual(s.staging_bytes(self.root), limit + 1)

    def test_aggregate_budget_resume_counts_only_remaining_bytes(self):
        self.start_pending()
        (self.pending / 'kinforge.exe.part').write_bytes(
            (self.source / 'kinforge.exe').read_bytes()[:5])
        limit = self.final_package_bytes()
        with self.assertRaisesRegex(s.StageError, 'Aggregate staging'):
            self.run_stage(total_budget=limit - 1)
        self.assertEqual((self.pending / 'kinforge.exe.part').stat().st_size, 5)
        self.assertEqual(self.run_stage(total_budget=limit)[0], 'staged and verified')
        self.assertEqual(s.staging_bytes(self.root), limit)

    def test_over_budget_existing_release_can_be_verified_without_mutation(self):
        self.run_stage()
        before = s.staging_bytes(self.root)
        self.assertEqual(self.run_stage(total_budget=1)[0], 'already verified')
        self.assertEqual(s.staging_bytes(self.root), before)

    def test_aggregate_lease_prevents_publication(self):
        with s.lease(self.root / s.BUDGET_LEASE):
            with self.assertRaises(OSError):
                self.run_stage()
        self.assertFalse(self.pending.exists())
        self.assertEqual(self.run_stage()[0], 'staged and verified')

    def test_aggregate_budget_rechecks_before_publication(self):
        original = s.verify_dir
        def grow(path, hashes, *, complete):
            original(path, hashes, complete=complete)
            if path == self.pending and complete:
                (self.root / 'unexpected-growth').write_bytes(b'x')
        with patch.object(s, 'verify_dir', side_effect=grow):
            with self.assertRaisesRegex(s.StageError, 'before publication'):
                self.run_stage(total_budget=self.final_package_bytes())
        self.assertTrue(self.pending.is_dir())
        self.assertFalse(self.final.exists())
        self.assertEqual(self.run_stage(total_budget=self.final_package_bytes() + 1)[0],
                         'staged and verified')

    def test_reserve_refusal(self):
        with self.assertRaises(s.StageError): s.stage(self.source, self.root, reserve=2**60)
        self.assertFalse(self.final.exists())
        self.assertFalse(self.pending.exists())

    def test_exclusive_lease(self):
        with s.lease(self.root / 'aaaaaaa-windows-x64.stage-lock'):
            with self.assertRaises(OSError): self.run_stage()
        self.assertEqual(self.run_stage()[0], 'staged and verified')

    def test_symlink_rejected(self):
        file = self.source / 'kinforge.exe'
        target = self.base / 'other'
        file.rename(target)
        try: file.symlink_to(target)
        except OSError: self.skipTest('Symlink creation unavailable')
        with self.assertRaises(s.StageError): self.run_stage()

    def test_hard_link_partial_never_modifies_target(self):
        self.start_pending()
        original = (self.source / 'kinforge.exe').read_bytes()
        target = self.base / 'unrelated'
        target.write_bytes(original[:5])
        part = self.pending / 'kinforge.exe.part'
        try: os.link(target, part)
        except OSError: self.skipTest('Hard-link creation unavailable')
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertEqual(target.read_bytes(), original[:5])
        self.assertFalse(self.final.exists())

    @unittest.skipUnless(os.name == 'nt', 'Windows junction regression')
    def test_junction_root_rejected(self):
        target = self.base / 'other'
        target.mkdir()
        junction = self.base / 'junction'
        result = subprocess.run(['cmd.exe', '/d', '/c', 'mklink', '/J',
                                 str(junction), str(target)],
                                capture_output=True, check=False)
        self.assertEqual(result.returncode, 0, result.stderr.decode(errors='replace'))
        try:
            with self.assertRaises(s.StageError):
                s.stage(self.source, junction, reserve=0)
            self.assertEqual(list(target.iterdir()), [])
        finally:
            os.rmdir(junction)

    def test_interprocess_lease(self):
        lock = self.root / 'aaaaaaa-windows-x64.stage-lock'
        code = ('import sys, errno\nfrom pathlib import Path\nimport stage_release as s\n'
                'try:\n    s.stage(Path(sys.argv[1]), Path(sys.argv[2]), reserve=0)\n'
                'except OSError as exc:\n'
                '    if exc.errno in (errno.EACCES, errno.EAGAIN):\n'
                '        sys.exit(73)\n'
                '    raise\n')
        with s.lease(lock):
            result = subprocess.run([sys.executable, '-B', '-c', code,
                                     str(self.source), str(self.root)],
                                    capture_output=True, timeout=15)
            self.assertEqual(result.returncode, 73,
                             result.stderr.decode(errors='replace'))
            self.assertFalse(self.final.exists())
        self.assertEqual(self.run_stage()[0], 'staged and verified')

    def test_missing_final_entry_refused(self):
        self.run_stage()
        (self.final / 'kinforge.exe').unlink()
        with self.assertRaises(s.StageError): self.run_stage()
        self.assertFalse((self.final / 'kinforge.exe').exists())


if __name__ == '__main__': unittest.main()
