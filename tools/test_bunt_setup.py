"""Verify the exact installer with no desktop, Start menu or registry changes."""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import time
from zipfile import ZipFile

from former_names import STAND_INS


def run(program, args):
    return subprocess.run(f'"{program}" {args}', timeout=180, creationflags=subprocess.CREATE_NO_WINDOW).returncode


def repair(setup, root, files):
    """What an antivirus took comes back from the Setup of the same version. All that is there stays."""
    args = f'/S /LOCAL /REPAIR /D={root}'
    lost = [root / name for name in ("bin/bunt-engine.exe", "BUNT.exe", "Uninstall BUNT.exe")]
    lost.append(max((root / entry.filename for entry in files), key=lambda path: len(path.parts)))
    kept = {root / name: b"player" for name in ("bunt.ini", "profiles.json", "mods/own.txt", "logs/run.log", "bench-watch.ps1")}
    kept[root / "bin/bindings.ini"] = b"edited"
    before = {path: path.read_bytes() for path in lost}
    original = (root / "bench-watch.ps1").read_bytes()
    for path, content in kept.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    for path in lost:
        path.unlink()
    stamp = root / "version.txt"
    version = stamp.read_bytes()
    # Another version would be mixed with this one.
    for other in (version + b"0", b"2020.01.01.1", b""):
        stamp.write_bytes(other)
        if run(setup, args) == 0 or any(path.exists() for path in lost):
            raise ValueError(f"repaired version {other!r}")
    stamp.write_bytes(version + b"\r\n")
    if run(setup, args):
        raise ValueError("repair failed")
    for path in lost:
        if path.read_bytes() != before[path]:
            raise ValueError(f"wrong repaired file {path.name}")
    # Damaged, and not missing.
    for path in lost[:2]:
        path.write_bytes(before[path][:100])
    if run(setup, args) or any(path.read_bytes() != before[path] for path in lost[:2]):
        raise ValueError("a damaged program was not repaired")
    for path, content in kept.items():
        if path.read_bytes() != content:
            raise ValueError(f"repair changed {path.name}")
    (root / "bench-watch.ps1").write_bytes(original)
    stamp.write_bytes(version)


def verify(setup, archive):
    with TemporaryDirectory() as tmp:
        # The long name: GitHub's runner has a short one in TEMP (RUNNER~1), and a shortcut answers with the long one.
        root = Path(tmp).resolve() / "BUNT test"
        args = f'/S /LOCAL /D={root}'
        if run(setup, args):
            raise ValueError("setup failed")
        with ZipFile(archive) as z:
            files = [entry for entry in z.infolist() if not entry.is_dir() and entry.filename not in STAND_INS]
            for entry in files:
                if hashlib.sha256(z.read(entry)).digest() != hashlib.sha256((root / entry.filename).read_bytes()).digest():
                    raise ValueError(f"wrong installed file {entry.filename}")
        if any((root / name).exists() for name in STAND_INS):
            raise ValueError("installed a stand-in for earlier updaters")
        shortcut = subprocess.run(
            ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
             "$dir = (Get-Location).Path; $link = (New-Object -ComObject WScript.Shell).CreateShortcut("
             "(Join-Path $dir 'BUNT.lnk')); "
             "\"$($link.TargetPath)|$($link.WorkingDirectory)|$($link.Arguments), expected in $dir\"; "
             "if ($link.TargetPath -ne (Join-Path $dir 'BUNT.exe') -or $link.WorkingDirectory -ne $dir "
             "-or $link.Arguments) { exit 1 }"],
            cwd=root, capture_output=True, text=True, creationflags=subprocess.CREATE_NO_WINDOW)
        if shortcut.returncode:
            raise ValueError(f"wrong shortcut {shortcut.stdout.strip()} {shortcut.stderr.strip()}")
        (root / "bin/bindings.ini").write_bytes(b"edited")
        (root / "bunt.ini").write_bytes(b"player")
        if run(setup, args) == 0:
            raise ValueError("overwrote a nonempty directory")
        # BUNT keeps the saves there. A folder of its own in it, so that a mistake here touches nobody's.
        inside = Path(os.environ["LOCALAPPDATA"]) / "BUNT" / f"setup-test-{os.getpid()}"
        if run(setup, f"/S /LOCAL /D={inside}") == 0 or inside.exists():
            raise ValueError("installed into the folder of the saves")
        repair(setup, root, files)
        uninstaller = root / "Uninstall BUNT.exe"
        if run(uninstaller, "/S"):
            raise ValueError("uninstall failed")
        for _ in range(300):
            if not uninstaller.exists():
                break
            time.sleep(.1)
        if any((root / f).exists() for f in ("BUNT.exe", "bin/bunt-engine.exe", "BUNT.lnk", uninstaller.name)):
            raise ValueError("incomplete uninstall")
        if (root / "bin/bindings.ini").read_bytes() != b"edited" or (root / "bunt.ini").read_bytes() != b"player":
            raise ValueError("player settings changed")
        print(f"PASS {len(files)} installed files, direct shortcut, nonempty folder, repair, uninstall and settings")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("setup", type=Path)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    verify(args.setup.resolve(), args.archive.resolve())
