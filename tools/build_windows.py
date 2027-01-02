"""Build the two Windows programs and assemble a local, checked BUNT package."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import urlopen
from zipfile import BadZipFile, ZIP_DEFLATED, ZipFile

from check_release_zip import bundle_problems, check_release
from build_setup import make_setup


ROOT = Path(__file__).resolve().parents[1]
# Redistributables, optional components, licenses and their matching source.
# Pin the same release as the upstream engine base. Never package a player install.
BASE_VERSION = "2026.12.30.1"
BASE_NAME = f"jaxe-v{BASE_VERSION}.zip"
REPO = "sak0a/BUNT"
RUNTIME_TAG = f"runtime-{BASE_VERSION}"
BASE_SHA256 = "25c19b5a849bf4439d78abb90de2f21edc6f0738008ea15b977027fd7ab4b19b"


# Package files that change with this checkout. A runtime of an older release has older ones: its benchmark
# watcher does not know the arguments of the new launcher.
FROM_SOURCE = ("bench-watch.ps1", "kerosene-patched/kerosene.patch", "CREDITS.md")
# Folders of release/ that go into the package whole. The runtime has a newer nightly build of OptiScaler that nobody
# checked for BUNT, so assemble() takes nothing of that folder from it.
SOURCE_FOLDERS = ("optiscaler", "licenses")
# Licence texts that this checkout has elsewhere, by their path in the package.
LICENSES = {
    "licenses/amd-fidelityfx/LICENSE.md": "release/optiscaler/Licenses/FidelityFX_v2_LICENSE.md",
    "licenses/d3d12-memory-allocator/LICENSE.txt": "crates/jaxe-gpu/d3d12ma/LICENSE.txt",
    "licenses/d3d12-memory-allocator/NOTICES.txt": "crates/jaxe-gpu/d3d12ma/NOTICES.txt",
    "licenses/nvidia-image-scaling/LICENSE.txt": "crates/jaxe-gpu/src/nis/LICENSE.txt",
    "licenses/vi-ultrawide/LICENSE.txt": "crates/jaxe-ultrawide/LICENSE-VI-Ultrawide",
    "licenses/fluent-icons/LICENSE.txt": "launcher/src/icons/LICENSE.txt",
    "licenses/fluxer-logo/LICENSE.txt": "launcher/src/icons/FLUXER.txt",
}
# Starters of an upstream package. BUNT.exe and BUNT Classic.cmd replace them.
UPSTREAM_ONLY = {"jaxe-launcher.exe", "jaxe-classic-launcher.cmd"}

RX = "jaxe-rx6000-engine-3.zip"
# Paired release assets. Keep the matching multiplayer source patch with its DLLs.
EXTRAS = {
    "sixm.dll": "022333e8f6bed65b22579dea1ad2c7c782cefc45c5a5b479a8c88e9832510de8",
    "sixm_host.dll": "8cee37547f8c92ca10597c939a2967cea97b381aeee11a811910b53fe774ecec",
    "fastermp-jaxe-source.patch": "d0a298c21cc00fb50cf3d5389184813261b57926e3cb3879dae4a143cbe94138",
    "jaxe-rx6000-engine-3.zip": "2c0aabca62c44169e2b4016985f795810d4c69d9e993c1d6dcde1ae9c1f79c8a",
}


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fetch_input(name, part):
    url = f"https://github.com/{REPO}/releases/download/{RUNTIME_TAG}/{name}"
    try:
        with urlopen(url, timeout=120) as source, part.open("wb") as target:
            shutil.copyfileobj(source, target)
    except HTTPError as error:
        if error.code != 404:
            raise
        # While the inputs are a draft, only maintainers can download them.
        # gh handles authentication. Never pass credentials to the build commands.
        try:
            subprocess.run(["gh", "release", "download", RUNTIME_TAG, "--repo", REPO,
                            "--pattern", name, "--output", str(part)], timeout=240, check=True)
        except (OSError, subprocess.SubprocessError) as exc:
            raise ValueError(f"cache {name} in target/package-cache or sign in to gh "
                             f"with maintainer access to {REPO}") from exc


def cached_input(cache, name, sha256):
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / name
    if not path.exists():
        print(f"Downloading {name} from {REPO}", flush=True)
        with TemporaryDirectory(dir=cache) as tmp:
            part = Path(tmp) / name
            fetch_input(name, part)
            if digest(part) != sha256:
                raise ValueError(f"downloaded {name} failed SHA-256 verification")
            part.replace(path)
    elif digest(path) != sha256:
        raise ValueError(f"invalid cached {path}, move it aside and rebuild")
    return path


def runtime_archive(cache):
    return cached_input(cache, BASE_NAME, BASE_SHA256)


def build_programs(root):
    launcher = root / "launcher"
    custom = os.environ.get("CARGO_TARGET_DIR")
    engine_target = Path(custom).resolve() if custom else root / "target"
    ui_target = engine_target / "launcher" if custom else launcher / "src-tauri/target"
    triple = os.environ.get("CARGO_BUILD_TARGET", "")
    if triple and triple != "x86_64-pc-windows-msvc":
        raise ValueError("the bundled runtime requires x86_64-pc-windows-msvc")
    target_args = ["--target", triple] if triple else []
    engine_env = dict(os.environ, CARGO_TARGET_DIR=str(engine_target))
    ui_env = dict(os.environ, CARGO_TARGET_DIR=str(ui_target))
    subprocess.run(["pnpm.cmd", "install", "--frozen-lockfile"], cwd=launcher, check=True)
    subprocess.run(["node", "tools/sync.mjs", "--check"], cwd=launcher, check=True)
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "jaxe", *target_args],
                   cwd=root, env=engine_env, check=True)
    subprocess.run(["pnpm.cmd", "tauri", "build", "--no-bundle", *target_args, "--", "--locked"],
                   cwd=launcher, env=ui_env, check=True)
    return engine_target / triple / "release", ui_target / triple / "release/BUNT.exe"


def shader_id(name):
    # build.rs names these directories after the compiled base shader, so they change with the compiler.
    return re.sub(r"(^|/)[0-9a-f]{16}/", r"\1KEY/", name)


def shader_list(sources):
    """Every file replacements() in apps/jaxe/build.rs writes, from the sources in shaders/replace.

    KEY stands for a directory named after the compiled base shader. Keep this in step with build.rs.
    A difference stops the package, so a new shader folder can never be left out unnoticed.
    """
    names = set()

    def add(folder, path):
        name = "/".join(filter(None, (folder, path.stem)))
        names.add(name + ".dxil")
        # compile() writes the shadow atlas format of each output beside it. The engine checks it.
        if b"shadow_atlas_byte.hlsli" in path.read_bytes():
            names.add(name + ".lit-v1")

    # replacements_in()
    for out, folder in {"": "", "finalgather": "finalgather", "finalgather-static": "finalgather",
                        "vignette": "vignette", "shader-work": "shader-work", "nvidia": "nvidia",
                        "fast-cs": "fast-cs", "by-hand": "by-hand"}.items():
        found = [p for p in (sources / folder).iterdir() if p.suffix in (".hlsl", ".views", ".interface")]
        if not found:
            raise ValueError(f"no replacement shaders in {sources / folder}")
        for path in found:
            if path.suffix != ".hlsl":
                names.add("/".join(filter(None, (out, path.name))))
                continue
            add(out, path)
            extra = {"b58eb3ca6ee46427.compute": "gather-verify", "3592426e3e9142d8.compute": "gather-verify",
                     "7c649c422f6208e4.pixel": "soft-bloom"}.get(path.stem)
            if extra:
                add("/".join(filter(None, (out, extra))), path)

    # lighting_variants()
    def variant(folder, shader, source=""):
        add(folder, sources / source / f"{shader}.compute.hlsl")

    def listed(name):
        return (sources / name).read_text(encoding="utf-8").split()

    binning, probe, temporal = "6d7fe7745ab9c6d8", "f22a76fcb967ee59", "34fb51b8a0312e82"
    for folder in ("ray-binning-guard", "ray-limit", "ray-binning-limit"):
        variant(folder + "/KEY", binning)
    for shader in listed("volume-work.txt"):
        variant("volume-work/KEY", shader)

    # compile_sound(): every replacement that traces, but the two with ray checks of their own.
    def traces(shader):
        text = (sources / f"{shader}.compute.hlsl").read_text(encoding="utf-8")
        return shader not in (binning, probe) and ("TraceRayInline(" in text or "trace_shadow_rays.hlsli" in text)

    for path in sources.glob("*.compute.hlsl"):
        if traces(shader := path.name.removesuffix(".compute.hlsl")):
            variant("ray-sound/KEY", shader)
    for shader in listed("polaris-compute.txt"):
        variant("polaris/KEY", shader)
        if shader in listed("contact-programs.txt"):
            for tier in ("low", "medium", "high"):
                variant(f"contact/{tier}/KEY", shader)
    for folder in ("motion-denoise", "spatial-denoise", "hybrid-denoise"):
        variant(folder + "/fast", temporal, "fast-cs")
        variant(folder, temporal, "lighting-history")
        variant(folder + "/stability", temporal, "lighting-history")
    for shader in ("4e816e1ef600ddcf", "559d9f0184e15fe3", "b1eb5db361c10621", "c07823591d4c66c0",
                   probe, "f607780aa8e502d0"):
        variant("radeon-lighting", shader)
        if traces(shader):
            variant("radeon-lighting/ray-sound/KEY", shader)
    for pack in ("", "radeon-lighting/"):
        for folder in ("probe-finite", "probe-limit", "probe-finite-limit"):
            variant(f"{pack}{folder}/KEY", probe)
    for shader in ("2dc364df5d3278b8", "940c2635dc1312f4"):
        variant("radeon-lighting/finalgather-static", shader, "finalgather")
        # Bounced light without ray tracing, beside each program it stands in for.
        for pack in ("fast-cs", "radeon-lighting/finalgather-static"):
            for folder in ("rt-off-indirect", "rt-off-world"):
                variant(f"{pack}/{folder}/KEY", shader, "finalgather")
    for shader in (temporal, "f0c91b4d2578f5bf"):
        variant("radeon-lighting/lighting-history", shader, "lighting-history")
    variant("radeon-lighting/lighting-history/stability", temporal, "lighting-history")
    # The texture counters, beside each program they count.
    for shader in ("2dc364df5d3278b8", "940c2635dc1312f4"):
        for folder in ("finalgather", "finalgather-static", "radeon-lighting/finalgather-static"):
            variant(folder + "/texture-reads/KEY", shader, "finalgather")
    variant("radeon-lighting/lighting-history/texture-reads/KEY", temporal, "lighting-history")
    # The tight texts, under the program each was compared with. The ray programs keep their guards.
    guards = {binning: ("ray-binning-guard", "ray-limit", "ray-binning-limit"),
              probe: ("probe-finite", "probe-limit", "probe-finite-limit")}
    for path in (sources / "tight").glob("*.compute.hlsl"):
        shader = path.name.removesuffix(".compute.hlsl")
        for folder in ("", *(f"/{guard}/KEY" for guard in guards.get(shader, ()))):
            variant("tight/KEY" + folder, shader, "tight")
    return names


def some(names):
    names = sorted(names)
    return ", ".join(names[:5]) + (f" and {len(names) - 5} more" if len(names) > 5 else "")


def shaders(folder, expected, inventory):
    """All shaders this build made. Refuse a missing, unknown, stale or empty file."""
    # The pinned runtime may only add to the list. It can never hide a shader that this checkout makes.
    expected = expected | {shader_id(n.removeprefix("bin/shader-replace/")) for n in inventory
                           if n.startswith("bin/shader-replace/") and not n.endswith("/")}
    files = {}
    found = {}
    for path in folder.rglob("*"):
        if path.is_dir() and not path.is_symlink():
            continue
        rel = path.relative_to(folder).as_posix()
        key = shader_id(rel)
        if key in found:
            raise ValueError(f"ambiguous shader {found[key]} and {rel}, rebuild with a clean target/shader-replace")
        if path.is_symlink() or not path.stat().st_size:
            raise ValueError(f"invalid shader file {rel}")
        found[key] = rel
        files["bin/shader-replace/" + rel] = path
    if missing := expected - found.keys():
        raise ValueError(f"missing local shader output {some(missing)}")
    if unknown := found.keys() - expected:
        raise ValueError(f"unexpected shader output {some(found[key] for key in unknown)}. Delete "
                         "target/shader-replace and rebuild. If build.rs now writes it, add it to shader_list()")
    return files


def from_source(root):
    """What the package takes from this checkout as it is, by the path in the package."""
    release = root / "release"
    files = {name: release / name for name in FROM_SOURCE}
    for folder in SOURCE_FOLDERS:
        found = [path for path in sorted((release / folder).rglob("*")) if path.is_file()]
        if not found:
            raise ValueError(f"nothing in {release / folder}")
        files.update({path.relative_to(release).as_posix(): path for path in found})
    files.update({name: root / path for name, path in LICENSES.items()})
    return files


def launcher_source(root):
    """The launcher before Export-Launcher.ps1 joins it. The pins in it decide which bundles it accepts."""
    release = root / "release"
    return b"\n".join(p.read_bytes() for p in (release / "jaxe.ps1", *sorted((release / "launcher").glob("*.ps1"))))


def check_runtime(root, runtime):
    """Before the long build, name each bundled file this launcher needs and the runtime lacks."""
    with ZipFile(runtime) as base:
        names = set(base.namelist())

        def read(name):
            if name in FROM_SOURCE:
                return (root / "release" / name).read_bytes()
            return base.read(name) if name in names else None

        problems = bundle_problems(launcher_source(root), read)
        old = {shader_id(n.removeprefix("bin/shader-replace/")) for n in names
               if n.startswith("bin/shader-replace/") and not n.endswith("/")}
        if retired := old - shader_list(root / "shaders/replace"):
            problems.append(f"bin/shader-replace has shaders this checkout does not make: {some(retired)}")
    if problems:
        raise ValueError(f"the runtime {runtime.name} cannot supply this launcher\n  - "
                         + "\n  - ".join(problems)
                         + "\nMake a new runtime as docs/windows-runtime.md describes")


def assemble(root, runtime, engine, launcher, script, archive, version, commit=""):
    release = root / "release"
    replace = {
        "BUNT.exe": launcher,
        "jaxe.ps1": script,
        "BUNT Classic.cmd": release / "BUNT Classic.cmd",
        "jaxe Launcher.cmd": release / "jaxe Launcher.cmd",
        "jaxe.ico": release / "jaxe.ico",
        "bin/jaxe.exe": engine / "jaxe.exe",
        "bin/bindings.ini": root / "bindings.ini",
        "bin/steam_api64.dll": engine / "steam_api64.dll",
        "bin/steam-controller-support/steam-controller-support.vdf":
            engine / "steam-controller-support/steam-controller-support.vdf",
        **from_source(root),
    }
    cache = root / "target/package-cache"
    inputs = {name: cached_input(cache, name, sha) for name, sha in EXTRAS.items()}
    replace.update({
        # Keep the pinned archive for offline repairs. BUNT distributes only a setup and a portable ZIP.
        "bin/BUNT-RX6000.zip": inputs[RX],
        "sixm/mods/sixm_host.dll": inputs["sixm_host.dll"],
        "sixm/mods/sixm/sixm.dll": inputs["sixm.dll"],
        "licenses/FasterMP/fastermp-jaxe-source.patch": inputs["fastermp-jaxe-source.patch"],
    })
    with ZipFile(runtime) as base, ZipFile(archive, "w", ZIP_DEFLATED, compresslevel=5) as out:
        replace.update(shaders(root / "target/shader-replace", shader_list(root / "shaders/replace"),
                               base.namelist()))
        for name in base.namelist():
            if (name in replace or name in ("version.txt", "commit.txt") or name.startswith("bin/shader-replace/")
                    or name.lower() in UPSTREAM_ONLY or name.startswith("optiscaler/")):
                continue
            out.writestr(name, base.read(name))
        for name, path in replace.items():
            if not path.is_file() or not path.stat().st_size:
                raise ValueError(f"missing or empty build output {name}")
            out.write(path, name)
        with ZipFile(inputs[RX]) as rx:
            names = rx.namelist()
            if "jaxe-rx6000.exe" not in names or not any(
                    n.startswith("shader-replace-rx6000/") and n.count("/") == 1
                    and n.lower().endswith(".dxil") for n in names):
                raise ValueError("missing RX 6000 files")
            for name in names:
                if name != "jaxe-rx6000.exe" and not name.startswith("shader-replace-rx6000/"):
                    raise ValueError("unexpected RX 6000 file")
                out.writestr("bin/" + name, rx.read(name))
        out.writestr("bin/jaxe-rx6000.ver", "3")
        out.writestr("sixm/version.txt", "v" + version)
        out.writestr("version.txt", version)
        if commit:
            # With the version: one left by another package says nothing about this one.
            out.writestr("commit.txt", f"{version} {commit}")
    count = check_release(archive, tag="v" + version if archive.name.startswith("BUNT-v") else None)
    print(f"Verified {count} ZIP entries")


def source_commit(root):
    """The commit that is built, with a + when files differ from it. Nothing without Git."""
    def git(*args):
        return subprocess.run(["git", *args], cwd=root, check=True, capture_output=True, text=True).stdout.strip()
    try:
        return git("rev-parse", "HEAD") + ("+" if git("status", "--porcelain", "--untracked-files=no") else "")
    except (OSError, subprocess.SubprocessError):
        return ""


def package(root, runtime, engine, launcher, version, commit=""):
    output = root / "target/package"
    output.mkdir(parents=True, exist_ok=True)
    name = f"BUNT-v{version}.zip" if version else "BUNT-Windows.zip"
    # Never replace the previous package until the new archive passes extraction.
    with TemporaryDirectory(dir=output) as temp:
        script = Path(temp) / "jaxe.ps1"
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass",
                        "-File", "tools/Export-Launcher.ps1", "-OutputPath", str(script)],
                       cwd=root, check=True)
        archive = Path(temp) / name
        assemble(root, runtime, engine, launcher, script, archive, version or BASE_VERSION, commit)
        checksum = Path(temp) / (name + ".sha256")
        checksum.write_text(f"{digest(archive)}  {name}\n", encoding="ascii")
        setup = Path(temp) / (f"BUNT-Setup-v{version}.exe" if version else "BUNT-Setup.exe")
        make_setup(archive, setup, version or BASE_VERSION)
        pair = archive.with_suffix(".pair.sha256")
        pair.write_text(f"{digest(setup)}  {setup.name}\n" + checksum.read_text(encoding="ascii"), encoding="ascii")
        setup.replace(output / setup.name)
        pair.replace(output / pair.name)
        print(f"Installer: {output / setup.name}")
        archive.replace(output / name)
        checksum.replace(output / checksum.name)
    print(f"Package: {output / name}")
    print(f"Launcher SHA-256: {digest(launcher)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="numeric release version, e.g. 2026.12.26.1")
    parser.add_argument("--check-runtime", type=Path, metavar="ZIP",
                        help="only check whether ZIP can become the pinned runtime, on any system")
    args = parser.parse_args()
    if args.check_runtime:
        try:
            check_runtime(ROOT, args.check_runtime)
            print(f"{args.check_runtime.name} has every bundled file this launcher needs\n"
                  f"SHA-256 {digest(args.check_runtime)}")
        except (OSError, ValueError, BadZipFile) as error:
            parser.exit(1, f"Unusable runtime: {error}\n")
        return
    if args.version and not re.fullmatch(r"[0-9]+(?:\.[0-9]+){1,3}", args.version):
        parser.error("use a numeric version without a leading v")
    if sys.platform != "win32":
        parser.error("build on Windows x64")
    try:
        runtime = runtime_archive(ROOT / "target/package-cache")
        check_runtime(ROOT, runtime)
        engine, launcher = build_programs(ROOT)
        package(ROOT, runtime, engine, launcher, args.version, source_commit(ROOT))
    except (OSError, ValueError, BadZipFile, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Windows build failed: {error}\n")


if __name__ == "__main__":
    main()
