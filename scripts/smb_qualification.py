"""Small synthetic SMB qualification. Never touches production releases."""
import errno
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import uuid
import zipfile
import stage_release as s

parent=Path(sys.argv[1])
s.ordinary(parent, True)
root=parent / (".kinforge-smb-qa-" + uuid.uuid4().hex)
root.mkdir()
print("Created isolated synthetic SMB test root", flush=True)
passed=False
try:
    with tempfile.TemporaryDirectory(dir=Path(__file__).parent) as tmp:
        package=Path(tmp).resolve()
        commit="a"*40
        (package/"VERSION.txt").write_text(commit+"\n",encoding="ascii")
        for name in ("kinforge.exe","kinforge-desktop.exe"):
            (package/name).write_bytes(("synthetic "+name).encode()*128)
        def bind():
            (package/"SHA256SUMS.txt").write_text("".join(
                f"{s.hash_file(package/n)}  {n}\n" for n in ("kinforge.exe","kinforge-desktop.exe")),encoding="ascii")
        bind()
        data=b"synthetic QA evidence"
        archive=package/"private-qualification.zip"
        with zipfile.ZipFile(archive,"w") as z:
            z.writestr("result.txt",data)
            z.writestr("SHA256SUMS.txt",hashlib.sha256(data).hexdigest()+"  result.txt\n")
        def bind_receipt():
            names=("kinforge.exe","kinforge-desktop.exe","private-qualification.zip")
            (package/"QUALIFICATION.txt").write_text(
                f"Kinforge-Qualification-Receipt: 2\nCommit: {commit}\n"
                + "".join(f"{s.hash_file(package/n)}  {n}\n" for n in names)
                + "\nSynthetic only\n",encoding="ascii")
        bind_receipt()
        _,hashes=s.package_info(package,1024*1024)
        pending=root/"aaaaaaa-windows-x64.pending"
        pending.mkdir()
        (pending/s.INVENTORY).write_bytes(s.inventory(hashes))
        part=pending/"kinforge.exe.part"
        original=(package/"kinforge.exe").read_bytes()
        part.write_bytes(original[:113])
        # Test a separate OS process contending for the actual SMB lease.
        lock=root/"aaaaaaa-windows-x64.stage-lock"
        child=("import errno,sys\nfrom pathlib import Path\nimport stage_release as s\n"
               "try:\n s.stage(Path(sys.argv[1]),Path(sys.argv[2]),reserve=0,byte_budget=1048576)\n"
               "except OSError as exc:\n if exc.errno in (errno.EACCES,errno.EAGAIN): sys.exit(73)\n raise\n")
        with s.lease(lock):
            r=subprocess.run([sys.executable,"-B","-c",child,str(package),str(root)],
                             cwd=Path(__file__).parent,capture_output=True,timeout=15)
            assert r.returncode==73,r.stderr.decode(errors="replace")
            assert part.read_bytes()==original[:113]
        print("PASS cross-process SMB lease excludes competing transfer",flush=True)
        state,final=s.stage(package,root,reserve=0,byte_budget=1024*1024)
        assert state=="staged and verified" and not pending.exists()
        assert (final/"kinforge.exe").read_bytes()==original
        print("PASS partial prefix, flush, same-root rename and complete checksum verification",flush=True)
        assert s.stage(package,root,reserve=0,byte_budget=1024*1024)[0]=="already verified"
        print("PASS idempotent SMB reopen and verification",flush=True)
        (package/"kinforge.exe").write_bytes(b"changed")
        bind()
        bind_receipt()
        try:
            s.stage(package,root,reserve=0,byte_budget=1024*1024)
        except s.StageError:
            pass
        else:
            raise AssertionError("conflicting published release accepted")
        assert (final/"kinforge.exe").read_bytes()==original
        print("PASS conflicting package refused; published synthetic binary unchanged",flush=True)
        # A different commit must also be excluded by the aggregate lease.
        commit="b"*40
        (package/"VERSION.txt").write_text(commit+"\n",encoding="ascii")
        bind_receipt()
        second_pending=root/"bbbbbbb-windows-x64.pending"
        with s.lease(root/s.BUDGET_LEASE):
            r=subprocess.run([sys.executable,"-B","-c",child,str(package),str(root)],
                             cwd=Path(__file__).parent,capture_output=True,timeout=15)
            assert r.returncode==73,r.stderr.decode(errors="replace")
            assert not second_pending.exists()
        print("PASS aggregate SMB lease excludes different-commit publisher",flush=True)
        _,second_hashes=s.package_info(package,1024*1024)
        projected=(s.staging_bytes(root)+len(s.inventory(second_hashes))
                   +sum((package/n).stat().st_size for n in s.FILES))
        try:
            s.stage(package,root,reserve=0,byte_budget=1024*1024,total_budget=projected-1)
        except s.StageError as exc:
            assert "Aggregate staging" in str(exc),str(exc)
        else:
            raise AssertionError("Aggregate SMB budget overrun accepted")
        assert not second_pending.exists()
        state,second=s.stage(package,root,reserve=0,byte_budget=1024*1024,total_budget=projected)
        assert state=="staged and verified" and not second_pending.exists()
        assert s.staging_bytes(root)==projected
        assert (final/"kinforge.exe").read_bytes()==original
        assert s.stage(package,root,reserve=0,total_budget=1)[0]=="already verified"
        print("PASS aggregate SMB capacity refusal, exact fit and read-only verification",flush=True)
        passed=True
finally:
    if passed:
        # Only the newly created, unique, synthetic test directory is removed.
        for path in root.rglob("*"):
            s.ordinary(path,path.is_dir())
        shutil.rmtree(root)
        assert not root.exists()
        print("PASS isolated synthetic NAS cleanup",flush=True)
    else:
        print("FAIL synthetic test root preserved for diagnosis:",root.name,flush=True)
print("SMB QUALIFICATION PASSED",flush=True)