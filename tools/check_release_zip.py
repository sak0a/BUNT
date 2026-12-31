"""Check a local Jaxe release ZIP before publishing it. Never run its contents."""

import argparse
import hashlib
import re
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import BadZipFile, ZipFile


QUICKSAVE_FILES = (
    "build.ps1", "quicksave.patch", "README.md", "source/LICENSE", "source/README.md",
    "source/CMakeLists.txt", "source/quicksave.ini", "source/tests/Hotkeys.cpp",
    "source/tests/Smoke.cpp", "source/src/Common.cpp", "source/src/Common.hpp",
    "source/src/Hook.cpp", "source/src/Hook.hpp", "source/src/Hotkeys.hpp",
    "source/src/Load.cpp", "source/src/Main.cpp", "source/src/NativeToast.cpp",
    "source/src/NativeToast.hpp", "source/src/Save.cpp",
)


# Other makers' files in a BUNT package, and the licence text each has to come with.
LICENSED = {
    "bin/D3D12/D3D12Core.dll": "licenses/d3d12-agility-sdk/LICENSE.txt",
    "bin/SDL3.dll": "licenses/sdl3/LICENSE.txt",
    "bin/vcruntime140.dll": "licenses/visual-cpp-runtime/LICENSE.txt",
    "bin/fsr/amd_fidelityfx_loader_dx12.dll": "licenses/amd-fidelityfx/LICENSE.md",
}


# What a BUNT package brings for playing: Steam Input, a save for a player who has none, the presets and the benchmark's save.
BROUGHT = (
    r"bin/steam_api64\.dll", r"bin/steam-controller-support/steam-controller-support\.vdf", r"saves/[^/]+\.zip",
    r"saves/presets/[^/]+\.zip", r"bench/save/[0-9A-F]{16}/[^/]+/SARC0015~[0-9a-f]{16}/v[0-9]+/manifest",
)


def bundle_problems(launcher, read):
    """Every bundled file this launcher needs that `read` cannot supply. It takes a package path and returns
    the bytes, or None for a missing file. Never load or run them."""
    problems = []
    # The standalone mod has no online fallback. Read its pin from the exported catalog.
    prone = re.search(rb"(?m)^[ \t]*AddProne\s*=\s*@\{", launcher)
    if prone:
        entry = re.split(rb"(?m)^[ \t]*Add\w+\s*=\s*@\{", launcher[prone.end():], maxsplit=1)[0]
        packed = re.search(rb"\bPacked\s*=\s*'([a-fA-F0-9]{64})'", entry)
        bundle = read("preinstalled/AddProne.zip")
        found = "missing" if bundle is None else "SHA-256 " + hashlib.sha256(bundle).hexdigest()
        wanted = "SHA-256 " + packed[1].decode().lower() if packed else "a Packed hash in its catalog entry"
        if found != wanted:
            problems.append(f"missing or mismatched preinstalled/AddProne.zip for this launcher: "
                            f"needs {wanted}, found {found}")
    if b"KeroseneChannel =" in launcher:
        tag = re.search(rb"\$KeroseneTag = 'v([^']+)'", launcher)
        for file in ("Kerosene.asi", "kerosene.patch", "LICENSE", "THIRD-PARTY.txt"):
            if not read("kerosene-patched/" + file):
                problems.append(f"missing managed Kerosene file kerosene-patched/{file}")
        # Check Windows resource strings without loading the ASI, including on Linux.
        menu = read("kerosene-patched/Kerosene.asi")
        if menu and (not tag or b"MZ" != menu[:2]
                     or "Kerosene for Jaxe (F12)".encode("utf-16le") not in menu
                     or ("\0" + tag[1].decode("ascii") + "\0").encode("utf-16le") not in menu):
            version = "v" + tag[1].decode("ascii") if tag else "a pinned version"
            problems.append("managed Kerosene build does not match the launcher: "
                            f"kerosene-patched/Kerosene.asi is not the {version} rebuild for Jaxe (F12)")
    return problems


def check_release(path, *, tag=None):
    path = Path(path)
    nvidia = path.name.startswith("jaxe-nvidia-4gb-")
    prefix = "jaxe-nvidia-4gb-v" if nvidia else "jaxe-v"
    if path.name.startswith("BUNT-v"):
        prefix = "BUNT-v"
    asset = re.fullmatch(prefix + r"([0-9]+(?:\.[0-9]+){1,3})\.zip", path.name)
    if not asset and (tag is not None or nvidia or path.name.startswith(prefix)):
        raise ValueError(f"expected package name {prefix}<version>.zip")
    if tag is not None:
        tags = (f"nvidia-v{asset[1]}",) if nvidia else (f"v{asset[1]}", f"jaxe-v{asset[1]}")
        if tag not in tags:
            raise ValueError(f"release tag {tag!r} does not match {path.name}")
    with ZipFile(path) as archive, TemporaryDirectory() as temp:
        # ZipInfo.filename silently replaces backslashes on Windows.
        names = [entry.orig_filename for entry in archive.infolist()]
        bad = [name for name in names if "\\" in name]
        if bad:
            raise ValueError(f"{len(bad)} entries use backslashes, including {bad[0]!r}")
        for name in names:
            if (not name or ":" in name or "\0" in name
                    or any(part in ("", ".", "..") for part in name.removesuffix("/").split("/"))):
                raise ValueError(f"invalid archive path {name!r}")
        if any(Path(name).name.rstrip(" .").casefold() == "jaxe launcher.exe" for name in names):
            raise ValueError("remove the retired jaxe Launcher.exe from the Windows package")
        if any(Path(name).name.rstrip(" .").casefold() == "jaxe-launcher.exe" for name in names):
            raise ValueError("remove the old jaxe-launcher.exe from the BUNT package")
        guides = {"readme.md", "amd-lighting.md", "memorymanagement.md", "rx6000.md"}
        for name in names:
            if name.casefold() in guides:
                raise ValueError(f"omit the top-level guide {name!r} from the playable package")
            leaf = Path(name).name.rstrip(" .").casefold()
            if (leaf in {"addspotify.zip", "zspotifyradiotrial.dll", "spotifyspatialaudio.exe",
                         "spotifyradiometadata.exe", "radiocontrolpanel.exe"}
                    or (leaf.startswith("spotifyradiobridgecli-") and leaf.endswith(".zip"))):
                raise ValueError(f"remove Spotify Radio from the Windows package: {name!r}")
        if len(set(names)) != len(names):
            raise ValueError("duplicate archive paths")
        # Use the platform extractor on a disposable directory. This also
        # checks decompression and CRCs, including files outside bin/.
        archive.extractall(temp)
        root = Path(temp)
        for required in ("jaxe Launcher.cmd", "BUNT.exe", "BUNT Classic.cmd",
                         "jaxe.ps1", "bin/jaxe.exe",
                         "bin/D3D12/D3D12Core.dll"):
            if required not in names or not (root / required).is_file():
                raise ValueError(f"missing extracted file {required}")
        launcher = (root / "jaxe.ps1").read_bytes()
        if b"spotify-radio-bridge" in launcher.lower():
            raise ValueError("remove the Spotify Radio download from the packaged launcher")
        if b"$PSScriptRoot\\launcher\\" in launcher:
            raise ValueError("package the standalone jaxe.ps1 from tools/Export-Launcher.ps1")
        with (root / "BUNT.exe").open("rb") as program:
            if program.read(2) != b"MZ":
                raise ValueError("BUNT.exe is empty or missing its Windows executable header")
        if rb'Open-NextLauncher "$PSScriptRoot\BUNT.exe"' not in launcher:
            raise ValueError("missing Tauri handover in jaxe.ps1")
        for name, classic in (("jaxe Launcher.cmd", False), ("BUNT Classic.cmd", True)):
            cmd = (root / name).read_bytes().lower()
            if b"%~dp0jaxe.ps1" not in cmd or (b"-classic" in cmd) != classic:
                raise ValueError(f"wrong launcher route in {name}")
        if problems := bundle_problems(launcher, lambda name: (
                (root / name).read_bytes() if (root / name).is_file() else None)):
            raise ValueError("; ".join(problems))
        if not any((root / "bin/shader-replace").glob("*.dxil")):
            raise ValueError("missing extracted bin/shader-replace shaders")
        if any(name.lower().startswith("vise-scripts/") for name in names):
            raise ValueError("vise-scripts is no longer part of the package")
        if any(name.lower() == "mods/quicksave.dll" for name in names):
            for file in QUICKSAVE_FILES:
                required = "licenses/quicksave/" + file
                if required not in names or not (root / required).is_file() or not (root / required).stat().st_size:
                    raise ValueError(f"missing or empty quicksave package file {required}")
        if path.name.startswith("BUNT"):
            for pattern in BROUGHT:
                if not any(re.fullmatch(pattern, name) for name in names):
                    raise ValueError(f"nothing in the package fits {pattern}")
            for file, text in LICENSED.items():
                if file in names and not ((root / text).is_file() and (root / text).stat().st_size):
                    raise ValueError(f"{file} needs its licence text {text}")
        if asset:
            stamp = root / "version.txt"
            if "version.txt" not in names or not stamp.is_file():
                raise ValueError("missing version.txt")
            if stamp.read_text(encoding="utf-8-sig").strip() != asset[1]:
                raise ValueError(f"version.txt does not match {path.name}")
        return len(names)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--tag", help="expected release tag, e.g. v2026.12.18.17")
    args = parser.parse_args()
    try:
        count = check_release(args.archive, tag=args.tag)
    except (ValueError, BadZipFile, OSError) as exc:
        parser.exit(1, f"FAIL {exc}\n")
    print(f"PASS {count} entries extracted from {args.archive.name}")
