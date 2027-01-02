"""The packages for tools/update_trial.ps1: the public one, and the same with the launcher of another checkout in it."""

import argparse
import hashlib
from pathlib import Path
import re
import sys
from urllib.request import urlopen
from zipfile import ZIP_DEFLATED, ZipFile

from build_windows import REPO, from_source
from former_names import ENGINE, GONE, SCRIPT, STAND_INS

VERSION = re.compile(r"[0-9]{4}\.[0-9]{1,2}\.[0-9]{1,2}\.[0-9]{1,3}")


def fetch(url, limit):
    with urlopen(url, timeout=300) as source:
        data = source.read(limit + 1)
    if len(data) > limit:
        raise ValueError(f"{url} has more than {limit} bytes")
    return data


def latest():
    """The version that every launcher is offered now: where GitHub leads for the latest release."""
    with urlopen(f"https://github.com/{REPO}/releases/latest", timeout=60) as page:
        version = page.geturl().rpartition("/tag/v")[2]
    if not VERSION.fullmatch(version):
        raise ValueError(f"the latest release is no version: {version}")
    return version


def public(version, folder):
    """The released package, compared with the release's own list of checksums."""
    name = f"BUNT-v{version}.zip"
    release = f"https://github.com/{REPO}/releases/download/v{version}"
    sums = fetch(f"{release}/SHA256SUMS.txt", 1 << 20).decode("ascii")
    wanted = [line.split()[0].lower() for line in sums.splitlines() if line.split()[1:] in ([name], ["*" + name])]
    path = folder / name
    # An earlier step may have it already.
    data = path.read_bytes() if path.exists() else fetch(f"{release}/{name}", 1 << 30)
    if wanted != [hashlib.sha256(data).hexdigest()]:
        raise ValueError(f"{name} failed SHA-256 verification")
    path.write_bytes(data)
    return path


def changed(old, new, root, program, version):
    """`old` with the launcher of the checkout `root`. The engine and everything else stays."""
    replace = {"BUNT.exe": program, "bunt.ico": root / "release/bunt.ico", **from_source(root)}
    replace |= {name: root / path for name, path in STAND_INS.items()}
    with ZipFile(old) as base, ZipFile(new, "w", ZIP_DEFLATED, compresslevel=1) as out:
        names = set(base.namelist())
        if missing := {"BUNT.exe", SCRIPT, "version.txt"} - names:
            raise ValueError(f"{old} is no package of BUNT, it lacks {', '.join(sorted(missing))}")
        for entry in base.infolist():
            # The released engine, under its name of today.
            if entry.filename == ENGINE:
                out.writestr("bin/bunt-engine.exe", base.read(entry))
            if entry.filename not in replace and entry.filename != "version.txt" and entry.filename.lower() not in GONE:
                out.writestr(entry, base.read(entry))
        for name, path in replace.items():
            out.write(path, name)
        out.writestr("version.txt", version)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--public", metavar="VERSION", required=True, help="the released version to update from, or latest")
    parser.add_argument("--checkout", type=Path, help="the checkout with the new launcher. Without it only the public package")
    parser.add_argument("--program", type=Path, help="its BUNT.exe")
    parser.add_argument("--broken", type=Path, help="a program that ends at once, for the round without a window")
    parser.add_argument("--folder", type=Path, required=True)
    args = parser.parse_args()
    if args.checkout and not (args.program and args.broken):
        parser.error("--checkout also needs --program and --broken")
    version = latest() if args.public == "latest" else args.public
    if not VERSION.fullmatch(version):
        parser.error("name the version as YYYY.MM.DD.N")
    args.folder.mkdir(parents=True, exist_ok=True)
    old = public(version, args.folder)
    (args.folder / "public.txt").write_text(version, encoding="ascii")
    print(f"From the released {version}")
    if not args.checkout:
        return
    # Later than every release of that day. Only the launcher on this machine ever hears of it.
    day = version.rpartition(".")[0]
    for number, program in ((998, args.broken), (999, args.program)):
        later = f"{day}.{number}"
        new = args.folder / f"BUNT-v{later}.zip"
        changed(old, new, args.checkout, program, later)
        print(f"{new.name}: {new.stat().st_size} bytes")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(f"No packages: {error}")
