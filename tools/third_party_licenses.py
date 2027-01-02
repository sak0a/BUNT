"""List every Rust and npm package inside bunt-engine.exe and BUNT.exe, with its licence texts.

Run it after a change to a lock file, to the Rust toolchain or to the licence of a package, and commit what it writes to
release/licenses. It reads the packages that cargo and pnpm have on this PC, so run `cargo fetch` in both workspaces and
`pnpm install --frozen-lockfile` in launcher/ first. It uses no network itself.

    python -B tools/third_party_licenses.py           writes the list
    python -B tools/third_party_licenses.py --check   only compares the list with the lock files, without cargo or pnpm
"""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib


ROOT = Path(__file__).resolve().parents[1]
FOLDER = "release/licenses"
LIST = FOLDER + "/rust-and-npm-packages.txt"
STD = FOLDER + "/rust-standard-library/COPYRIGHT-library.html"
TARGET = "x86_64-pc-windows-msvc"
ENGINE, WINDOW, SCRIPTS = "bunt-engine.exe", "BUNT.exe", "The window of BUNT.exe (npm)"
LOCKS = {"Cargo.lock": (ENGINE,), "launcher/src-tauri/Cargo.lock": (WINDOW,), "launcher/pnpm-lock.yaml": (SCRIPTS,)}
# npm: the dependencies of launcher/package.json, and what Vite adds of its own to every bundle, two small helpers.
ADDED_BY_THE_BUNDLER = ("vite",)
# Licences that a program under the GPL 3.0 or later may contain, as SPDX names them.
FITTING = {"0BSD", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "BSL-1.0", "CC0-1.0", "GPL-3.0-or-later", "ISC", "MIT",
           "MIT-0", "MPL-2.0", "Unicode-3.0", "Unlicense", "Zlib"}
# What a package brings along of others under terms that its own licence does not name.
REMARKS = {
    "steamworks-sys": "It also has Valve's Steamworks headers and library, © Valve Corporation, under Valve's own terms.",
    "webview2-com-sys": "It also has Microsoft's WebView2 loader: webview2/LICENSE.txt and webview2/NOTICE.txt.",
}
TEXT = re.compile(r"(?i)^(un)?licen[cs]e|^(copying|copyright|notice|third[-_ ]?party)")
NOT_SHIPPED = {"tests", "test", "examples", "benches", "node_modules", "target"}


def fits(expression):
    """Whether one of the choices that an SPDX expression gives fits. Older packages write a slash for OR."""
    tokens = re.findall(r"[()]|[^\s()]+", expression.replace("/", " OR "))

    def either():
        found = both()
        while tokens and tokens[0] == "OR":
            tokens.pop(0)
            found = both() or found
        return found

    def both():
        found = one()
        while tokens and tokens[0] == "AND":
            tokens.pop(0)
            found = one() and found
        return found

    def one():
        token = tokens.pop(0) if tokens else ""
        if token == "(":
            found = either()
            return bool(tokens) and tokens.pop(0) == ")" and found
        if tokens and tokens[0] == "WITH":
            # An exception only adds permissions.
            del tokens[:2]
        return token in FITTING

    return bool(tokens) and either() and not tokens


def texts(folder):
    """The licence and notice files of a package, also those of code of others that it brings along."""
    found = []
    for path in sorted(folder.rglob("*")):
        inside = path.relative_to(folder).parts
        if path.is_file() and TEXT.match(path.name) and path.suffix.lower() not in (".rs", ".js", ".cjs", ".ts", ".spdx") \
                and not NOT_SHIPPED & set(inside[:-1]):
            text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip("\n")
            if text.strip():
                found.append(("/".join(inside), text))
    return found


def cargo(manifest, *args):
    return subprocess.run(["cargo", *args, "--locked", "--offline", "--manifest-path", str(manifest)], cwd=manifest.parent,
                          capture_output=True, encoding="utf-8", check=True).stdout


def crates(manifest):
    """What is linked into the program: normal dependencies for Windows. No macros and nothing that only builds or tests."""
    tree = cargo(manifest, "tree", "--target", TARGET, "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}")
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    known = json.loads(cargo(manifest, "metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]
    known = {(p["name"], "v" + p["version"]): p for p in known if p["source"]}
    # Packages without a source are our own.
    own = {line.split()[0] for line in tree.splitlines() if str(ROOT) in line}
    if lost := {name for name, version in linked - known.keys()} - own:
        raise ValueError(f"cargo does not know {', '.join(sorted(lost))}")
    return [(p["name"], p["version"], p["license"] or "", texts(Path(p["manifest_path"]).parent))
            for key, p in sorted(known.items()) if key in linked]


def scripts(launcher):
    names = list(json.loads((launcher / "package.json").read_text(encoding="utf-8"))["dependencies"])
    found = []
    for name in sorted([*names, *ADDED_BY_THE_BUNDLER]):
        folder = launcher / "node_modules" / name
        package = json.loads((folder / "package.json").read_text(encoding="utf-8"))
        if package.get("dependencies") and name in names:
            raise ValueError(f"{name} has dependencies of its own now: add them to scripts()")
        found.append((name, package["version"], package["license"], texts(folder)))
        if (folder / "external/tslib/tslib.es6.js").is_file():
            head = (folder / "external/tslib/tslib.es6.js").read_text(encoding="utf-8").split("*/")[0]
            found[-1][3].append(("external/tslib", head.strip("/* \n")))
    return found


def locked(root):
    """Every package that a lock file takes from outside, by the lock file."""
    found = {}
    for name in LOCKS:
        text = (root / name).read_text(encoding="utf-8")
        if name.endswith(".lock"):
            found[name] = {f"{p['name']} {p['version']}" for p in tomllib.loads(text)["package"] if "source" in p}
        else:
            packages = text.split("\npackages:\n")[1].split("\nsnapshots:\n")[0]
            found[name] = {" ".join(m) for m in re.findall(r"(?m)^  '?((?:@[^/\s]+/)?[^@\s']+)@([^:'\s]+)'?:$", packages)}
        if not found[name]:
            raise ValueError(f"no packages in {name}")
    return found


def toolchain(root):
    return tomllib.loads((root / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]


def write(root):
    programs = {ENGINE: crates(root / "apps/bunt-engine/Cargo.toml"), WINDOW: crates(root / "launcher/src-tauri/Cargo.toml"),
                SCRIPTS: scripts(root / "launcher")}
    numbers, bad = {}, []
    out = ["Rust and npm packages in bunt-engine.exe and BUNT.exe", "",
           "Made by tools/third_party_licenses.py from the packages themselves. The numbers lead to the texts at the end,",
           "where equal texts are once. Texts for other files of BUNT are beside this one.", ""]
    for program, packages in programs.items():
        out += [f"== {program}", ""]
        for name, version, licence, found in packages:
            if not fits(licence):
                bad.append(f"{name} {version} ({program}): {licence or 'no licence named'}")
            for path, text in found:
                numbers.setdefault(text, (len(numbers) + 1, f"{name} {version}, {path}"))
            marks = " ".join(f"[{number}]" for number in sorted({numbers[text][0] for _, text in found}))
            line = f"{name} {version} | {licence} | {marks or 'The package has no licence text.'}"
            out.append(line + (f" {REMARKS[name]}" if name in REMARKS else ""))
        out.append("")
    version = toolchain(root)
    out += ["== Rust standard library, in both programs", "",
            f"{version} | MIT OR Apache-2.0 | rust-standard-library/COPYRIGHT-library.html, as it comes with the toolchain", ""]
    for name, packages in locked(root).items():
        inside = {f"{p[0]} {p[1]}" for program in LOCKS[name] for p in programs[program]}
        out += [f"== In {name} and not in the programs: for building, for tests or for other systems", "",
                *sorted(packages - inside), ""]
    for text, (number, origin) in numbers.items():
        out += [f"== [{number}] {origin}", "", text, ""]
    (root / FOLDER).mkdir(parents=True, exist_ok=True)
    (root / LIST).write_text("\n".join(out), encoding="utf-8", newline="\n")
    sysroot = subprocess.run(["rustc", "+" + version, "--print", "sysroot"], capture_output=True, text=True, check=True).stdout
    (root / STD).parent.mkdir(exist_ok=True)
    shutil.copyfile(Path(sysroot.strip()) / "share/doc/rust/COPYRIGHT-library.html", root / STD)
    for program, packages in programs.items():
        print(f"{program}: {len(packages)} packages, without a text: "
              + (", ".join(f"{p[0]} ({p[2]})" for p in packages if not p[3]) or "none"))
    print(f"{len(numbers)} texts, {(root / LIST).stat().st_size} bytes")
    if bad:
        raise ValueError("these licences do not fit the GPL 3.0 or later, or nobody looked at them:\n  - " + "\n  - ".join(bad))


def problems(root):
    """What the list lacks or has too much, compared with the lock files alone."""
    parts = re.split(r"(?m)^== (.+)\n", (root / LIST).read_text(encoding="utf-8"))
    parts = dict(zip(parts[1::2], parts[2::2]))
    lines = {name: {line.split(" | ")[0] for line in body.splitlines() if line} for name, body in parts.items()}
    found = []
    for name, packages in locked(root).items():
        other = next((body for title, body in lines.items() if title.startswith(f"In {name} and not")), set())
        known = other.union(*(lines.get(program, set()) for program in LOCKS[name]))
        found += [f"{name} has {package}, the list does not" for package in sorted(packages - known)]
        found += [f"the list has {package}, {name} does not" for package in sorted(known - packages)]
    if toolchain(root) not in lines.get("Rust standard library, in both programs", ()) or not (root / STD).is_file():
        found.append(f"the list has another Rust than {toolchain(root)}")
    return found


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", action="store_true")
    try:
        if not parser.parse_args().check:
            write(ROOT)
        if wrong := problems(ROOT):
            raise ValueError("run tools/third_party_licenses.py again:\n  - " + "\n  - ".join(wrong))
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(getattr(error, "stderr", ""), file=sys.stderr)
        parser.exit(1, f"FAIL {error}\n")
    print("The list names every package of the lock files")
