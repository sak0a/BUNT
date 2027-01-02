#!/usr/bin/env python3
"""Gives every file, folder and word of Jaxe's the name of BUNT: crates, switches, programs, folders, docs.

    python -B tools/to_bunt.py                    the files of this checkout (nothing may be uncommitted)
    python -B tools/to_bunt.py --check            what is left of the old names, and whether the keys of the shaders stay
    python -B tools/to_bunt.py --tree REV         writes the renamed tree of any commit and prints its id
    python -B tools/to_bunt.py --commits A..B     writes commits of Jaxe's as ours, one by one, and prints the last; each
                                                  can then be taken with git cherry-pick
    --agents                                      also AGENTS.md and the skills, which tell agents how to work here

The same input always gives the same result, whatever was renamed before: a file that has our names already is left alone.
So work goes on under any names and is renamed last, and what Jaxe changes later comes in through --commits.

`WHAT STAYS` below is the whole list of what keeps the old name, and why.
"""
import argparse
import collections
import functools
import os
import re
import subprocess
import sys

# ---- WHAT STAYS ----

# Files whose text is not ours to change. The folder they lie in gets the new name all the same.
STAYS = [
    (r"(?:.*/)?(?:LICENSE|LICENCE|COPYING|NOTICES?)[^/]*", "the licences and notices of others and our own"),
    (r"release/licenses/(?!rust-and-npm-packages).*", "licence texts, byte for byte"),
    (r"tools/to_bunt\.py|tools/test_to_bunt\.py", "this list"),
    (r"tools/(?:test_)?former_names\.py", "what a package has or had under the old names, and the package of Jaxe that ours is made from"),
    (r"crates/bunt-names/.*", "the one place that still knows the old names"),
    (r"launcher/src/former\.ts", "what the launcher's window saved under the old names"),
    (r"launcher/src-tauri/src/updates/former(?:\.rs|/.*)|release/former/.*",
     "what a package needs for the updaters of older versions"),
    (r"tools/update_trial\.ps1", "the test that updates from an older version, with its files and folders"),
    (r"tools/report-relay/(?:src/former\.js|test/former\.test\.mjs)", "the names that older launchers send to the server"),
]
# Only with --agents: they are instructions, and the owner decides about them.
AGENTS = r"AGENTS\.md|CLAUDE\.md|\.agents/.*|\.github/copilot-instructions\.md"
SKILL = r"jaxe-(?:issues|performance|process-prs|pr|regression|release|security)\b"

# Words that stay, wherever they are.
WORDS = [
    (r"JaxeMaster(?:\\?/Jaxe[^\s)\"'`<>\]\\]*)?", "Jaxe's repository, its issues and its files as they are called there"),
    (r"[\w.-]*jaxe-reports\.workers\.dev", "the address of the report server, which older versions use as well"),
    (r"git\.gtahub\.st/MrEikka/jaxe[^\s)\"'`]*", "the same"),
    (r"(?<=#)[\w-]*-jaxe[\w-]*", "links to the sections about Jaxe"),
    (r"(?i:jaxe\.ps1|jaxe launcher\.(?:cmd|exe)|jaxe-irradiance-limit\.cmd)", "the starters of the launcher before BUNT.exe, which older versions have"),
    (r"jaxe-copy\.txt", "a note that older launchers left beside a library"),
    (r"fastermp-jaxe-source\.patch|jaxe-rx6000-engine-\d\.zip", "files of a release of Jaxe's that we take in by their hash"),
]
# Names inside the package of Jaxe's that ours is made from.
BASE = (r"tools/(?:test_)?build_windows\.py|docs/windows-runtime\.md",
        r"jaxe-v(?=[\d{$.])|(?i:jaxe-launcher\.exe|jaxe-classic-launcher\.cmd)|(?<=\| `bin/)jaxe\.exe")

# Words that stay in some files, where they stand like this.
MOVES = "the folder of Jaxe, which a player's files move out of"
THERE = [
    (r"launcher/src-tauri/src/play/presence\.rs", r'(?<=PICTURE: &str = ")jaxe', "a picture's name at Discord, in Jaxe's application"),
    (r"launcher/src-tauri/src/(?:saves/(?:home|home/tests|known|known/cases|sources|mod)|shaders/(?:own|own/tests|cache)|install)\.rs",
     r"(?<=local/)jaxe\b|(?<=folder of Jaxe, `%LOCALAPPDATA%\\)jaxe\b", MOVES),
    (r"launcher/src-tauri/src/mcp/clients/tests\.rs", r'(?<=\{")jaxe(?=":)|(?<=servers\.)jaxe(?=\])|jaxe-launcher\.exe', "the entry of Jaxe's own launcher, which is not ours"),
    (r"launcher/src-tauri/tests/known/saves\.txt", r"(?<=local/)jaxe\b", MOVES),
    (r"launcher/src-tauri/tests/known/play-discord\.txt", r'(?<=image":")jaxe', "a picture's name at Discord, in Jaxe's application"),
    (r"launcher/src-tauri/src/transfer/shortcut\.rs", r"(?<=[\\\"])jaxe(?=\.ico)", "the picture of older links"),
    (r"README\.md|release/release-notes\.md", r"(?<=`%LOCALAPPDATA%\\)jaxe(?=`, the folder of Jaxe|\\cache` to `|\\cache\\` instead if|` again)", MOVES),
]

# Jaxe itself is meant: who made something, where it comes from, what it was compared with.
ORIGIN = re.compile("|".join([
    r"Jaxe(?:'s|’s)?(?=\s(?:#\d|PR\b|issue \d|pull|v?20\d\d\b|v?\d+\.\d+\.\d|[0-9a-f]{7,40}\b|Linux|for Linux|up to|upstream))",
    r"(?<=[Ff]rom )Jaxe\b|(?<=gainst )Jaxe\b|(?<=pstream )Jaxe\b|(?<=way of )Jaxe\b|(?<=akavc's )Jaxe\b|(?<=back to )Jaxe\b",
    r"(?<=[Aa]dapted for )Jaxe\b|(?<=version of )Jaxe\b|(?<=older of )Jaxe\b",
    r"Jaxe(?='s (?:own (?:code|build|package|release)|own\.|[Ll]inux|release|package|repository|rebuild|build of|patch|README))",
    r"Jaxe(?='s (?:changes|developers|engine` \|))",
    r"(?<=folder of )Jaxe\b(?=,)|(?<=BUNT and )Jaxe\b(?= have)|(?<=the cache with )Jaxe\b|(?<=play in )Jaxe\b|(?<=the shader compiler, )Jaxe\b",
    r"Jaxe(?=[’']s (?:folder|save profiles)\b| and versions of BUNT| as well:| is installed beside BUNT)",
]))
# In these files, sections and lines both programs have a part.
MOVE = re.compile(r"launcher/src-tauri/src/(?:saves/(?:home|home/tests|sources)|shaders/(?:own|own/tests))\.rs")
MOVE_TEXT = re.compile(r'\s*"(?:saves\.(?:home|newer)|shaders\.own|tooldesc\.Shader Cache)')
BOTH = re.compile(r"BUNT and Jaxe|gainst Jaxe|back to Jaxe|[Cc]redits|[Ll]icen[cs]e", re.I)
CREDITS = re.compile(r"(?:.*/)?CREDITS\.md|release/release-notes\.md|docs/windows-runtime\.md")

# The keys of translated shaders are made from these texts, a store of gigabytes from the decoder's, and shaders/replace/tight
# names the texts it was compared with by their hash. They get names of the same length, letter by letter, so that `was` can
# give back the text before. Nothing else may be done to them.
KEYED = re.compile(r"crates/(?:jaxe|bunt)-shader/(?:src|key-sources)/.*"
                   r"|crates/(?:jaxe|bunt)-gpu/src/shader_cache/dxc\.rs"
                   r"|crates/(?:jaxe|bunt)-formats/src/bcpack(?:\.rs|/avx2\.rs)"
                   r"|shaders/replace/(?:fast-cs/)?[0-9a-f]{16}\.compute\.hlsl")

# ---- WHAT IT BECOMES ----

# Longer names first. In files and in words.
NAMES = [
    ("apps/jaxe", "apps/bunt-engine"),
    ("apps\\jaxe", "apps\\bunt-engine"),
    ("jaxe Launcher", "BUNT Launcher"),
    ("jaxe.exe", "bunt-engine.exe"),
    ("JAXE.exe", "BUNT-ENGINE.exe"),
    ("JAXE.EXE", "BUNT-ENGINE.EXE"),
    ("jaxe\\.exe", "bunt-engine\\.exe"),
    ("jaxe\\\\.exe", "bunt-engine\\\\.exe"),
    ("jaxe.pdb", "bunt_engine.pdb"),
    ("X-Jaxe-Tester", "X-BUNT-Tester"),
    ("CARGO_BIN_EXE_jaxe", "CARGO_BIN_EXE_bunt-engine"),
]
# The package of the engine has the name of its program.
NAMED = re.compile(r"(?:-p|--bin|--package|--exclude)[ ,\"']+$")
# The program as a command.
COMMANDS = ("gpu-probe|replay-bc1|replay-light|replay-frame|cpu-probe|import-ps5-save|install-shaders|pack-shaders|"
            "pack-pipelines|rollback-shaders|inspect|census|lib-exports|shader-info|feedback-shader|translate|run|config|"
            "zip-logs|precompile|bindings|shader-archive|take-pipeline-lists|repair-pipelines|nv-profile")
COMMAND = re.compile(rf"(?<![\w./\\-])jaxe(?= (?:{COMMANDS})\b(?! (?:of|is|was|ends)))")
# The program in the middle of a sentence, also in a text that the program says, and in the name of such a text (g.jaxe keys).
# A variable of that name is not.
PHRASE = re.compile(r"(?<![\w./\\@$:-])(?<!-p )(?<!--bin )(?<!--package )(?<!b\")jaxe(?=['’]s| {1,2}(?!in \[)[A-Za-z])"
                    r"|(?<=<title>)jaxe(?=<)|(?<=\bg\.)jaxe(?= [a-z])")
# The folder of a player: %LOCALAPPDATA%\\BUNT, which BUNT has had for a while.
FOLDER = re.compile(r"(?i:local(?:_?appdata)?(?:\$\{slash\}|[%\"'}\])]*[\\/]+)"
                    r"|\blocal(?:\"\))?\.join\(\"|\(\"local\"\), \")$")
# The program among those that run.
PROCESS = re.compile(r"(?<=Get-Process )jaxe\b(?=[, ])|(?<=\{ ')jaxe(?=' \} \})")

WORD = re.compile("jaxe", re.I)
SLASH = (".rs", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".cpp", ".h", ".hpp", ".hlsl", ".hlsli", ".cs", ".css")
HASH = (".py", ".ps1", ".psm1", ".sh", ".toml", ".yml", ".yaml", ".nsi")
PROSE = (".md", ".txt", ".html", ".svg")
LANGUAGES = re.compile(r"(?:locales|launcher/src/(?:locales|translations|strings))/.*\.json|release/launcher/lang-[\w-]+\.ps1")


def letters(text):
    """The same letters with our name. `was` undoes it."""
    return WORD.sub(lambda m: {"jaxe": "bunt", "JAXE": "BUNT", "Jaxe": "Bunt"}[m[0]], text)


def was(text, changed=()):
    """What `bunt_names::was` gives: the text that a key is made from. `changed`: lines that it knows to be new."""
    for now, before in changed:
        text = text.replace(now, before)
    return re.sub("bunt", lambda m: {"bunt": "jaxe", "BUNT": "JAXE", "Bunt": "Jaxe"}.get(m[0], m[0]), text, flags=re.I)


def stays(path, agents):
    if not agents and re.fullmatch(AGENTS, path):
        return "instructions for agents: --agents"
    return next((why for pattern, why in STAYS if re.fullmatch(pattern, path)), None)


def new_path(path, agents=False):
    if not agents and re.fullmatch(AGENTS, path):
        return path
    path = re.sub(r"^apps/jaxe/", "apps/bunt-engine/", path)
    parts = []
    for part in path.split("/"):
        for old, new in NAMES:
            part = part.replace(old, new)
        parts.append(letters(part))
    return "/".join(parts)


def comment_at(line, ext):
    """Where the comment of a line of source begins."""
    if ext in SLASH:
        if re.match(r"\s*(?:/?\*|<!--)", line):
            return 0
        at = re.search(r"(?<!:)//", line)
        return at.start() if at else len(line)
    if ext in HASH:
        at = re.search(r"(?:^|\s)#(?![{\[!])", line)
        return at.start() if at else len(line)
    return len(line)


def in_code(line, at):
    """Inside `...` of a comment or a text."""
    return line.count("`", 0, at) % 2 == 1 and "`" in line[at:]


class Renamer:
    def __init__(self, agents=False):
        self.agents = agents
        words = [w for w, _ in WORDS] + ([] if agents else [rf"(?<=skills/){SKILL}|(?<=[$/]){SKILL}"])
        self.words = re.compile("|".join(words))
        self.base = re.compile(BASE[0]), re.compile(BASE[1])
        self.cache = {}

    def line(self, line, ext, prose, kept_word, both):
        """`prose`: the line is a text that people read. `kept_word`: more words that stay. `both`: of Jaxe and of us."""
        free = ext == ".json"  # A text of a language may begin with the name.
        safe = [m.span() for m in self.words.finditer(line)]
        if kept_word:
            safe += [m.span() for m in kept_word.finditer(line)]
        safe += [m.span() for m in ORIGIN.finditer(line)]
        both = both or ext == ".md" and re.search(r"\bBUNT\b", line)
        said = 0 if prose else comment_at(line, ext)
        out, at = [], 0
        while found := WORD.search(line, at):
            start, end = found.span()
            word = found[0]
            inside = next((s for s in safe if s[0] <= start < s[1]), None)
            if inside:
                out.append(line[at:max(inside[1], end)])
                at = max(inside[1], end)
                continue
            out.append(line[at:start])
            at = end
            name = next(((o, n) for o, n in NAMES for shift in [o.lower().find("jaxe")]
                         if start >= shift and line.startswith(o, start - shift)), None)
            if name:
                old, new = name
                shift = old.lower().find("jaxe")
                # What stands before the word in the name is the same in both, or the name begins with it.
                out.append(new[shift:])
                at = start - shift + len(old)
                continue
            before, after = line[:start], line[end:]
            # \n and \u3002 of a string stand before the word, not in it.
            joined = (re.search(r"[A-Za-z0-9_]$", before) and not re.search(r"(?<!\\)\\(?:[nrt]|u[0-9a-f]{4})$", before)
                      or re.match(r"[A-Za-z0-9_]", after))
            if word == "JAXE":
                out.append("BUNT")
            elif word == "jaxe" and after.startswith("::") and not joined:
                out.append("bunt_engine")  # as Rust calls the program, in its log
            elif word == "jaxe" and not joined and FOLDER.search(before) and not re.match(r"[-.]\w", after):
                out.append("BUNT")
            elif joined:
                out.append({"jaxe": "bunt", "Jaxe": "Bunt"}.get(word, "BUNT"))
            elif word == "Jaxe":
                out.append("Jaxe" if both and not re.match(r"[\\/-]\w", after) else "BUNT")
            elif (COMMAND.match(line, start) or PROCESS.match(line, start)
                  or NAMED.search(before) and not re.match(r"[\w-]", after)):
                out.append("bunt-engine")
            elif PHRASE.match(line, start):
                out.append("BUNT")
            elif (start >= said and not in_code(line, start)
                  and not re.search(r"[\w/\\.@$:-]$|(?:-p|--bin|--package) $", before)
                  and (prose and free or not re.search(r"[\"']$", before))
                  and re.match(r"(?:['’]\w|-[A-ZÄÖÜ]|[\s,;)!?+\"“”]|\.(?!\w)|$|[^\x00-\x7f])", after)):
                out.append("BUNT")
            else:
                out.append("bunt")
        out.append(line[at:])
        return "".join(out)

    def letters(self, text):
        """`letters`, but where Jaxe itself is meant. `was` leaves that as it is."""
        out, at = [], 0
        for stay in re.finditer(f"(?:{self.words.pattern})|(?:{ORIGIN.pattern})", text):
            out += [letters(text[at:stay.start()]), stay[0]]
            at = stay.end()
        return "".join(out) + letters(text[at:])

    def text(self, path, text):
        if stays(path, self.agents):
            return text
        if KEYED.fullmatch(path):
            return self.letters(text)
        if re.fullmatch(r"(?:apps/(?:jaxe|bunt-engine)/Cargo\.toml|Cargo\.lock)", path):
            text = text.replace('\nname = "jaxe"\n', '\nname = "bunt-engine"\n')
        ext = os.path.splitext(path)[1].lower()
        # What was a comment in the source of the runtime is a text here.
        prose = ext in PROSE and "/tests/" not in path or bool(LANGUAGES.fullmatch(path)) or path.endswith("README.txt")
        kept = self.base[1] if self.base[0].fullmatch(path) else None
        kept = next((re.compile(word) for file, word, _ in THERE if re.fullmatch(file, path)), kept)
        credits = bool(CREDITS.fullmatch(path) or MOVE.fullmatch(path))
        both, fence, out = credits, False, []
        for line in text.split("\n"):
            if ext == ".md":
                if line.lstrip().startswith("```"):
                    fence = not fence
                elif not fence and (head := re.match(r"#+ (.*)", line)):
                    both = credits or bool(BOTH.search(head[1]))
            if WORD.search(line):
                line = self.line(line, ext, prose and not fence, kept, both or ext == ".json" and MOVE_TEXT.match(line))
            out.append(line)
        text = "\n".join(out)
        if re.fullmatch(r"launcher/src/locales/.*\.json", path):
            return in_order(text)
        return locked(text) if os.path.basename(path) == "Cargo.lock" else text

    def blob(self, path, data):
        if b"\0" in data or not re.search(rb"jaxe", data, re.I):
            return data
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            return data
        return self.text(path, text).encode("utf-8")


def in_order(text):
    """The texts of a language stand in the order of their names, one in a line (launcher/tools/sync.mjs)."""
    head, *lines, tail = text.rstrip("\n").split("\n")
    lines = sorted((line.rstrip(",") for line in lines), key=lambda line: re.match(r'\s*"((?:[^"\\]|\\.)*)"', line)[1])
    return "\n".join([head, *(line + "," for line in lines[:-1]), *lines[-1:], tail]) + "\n"


def locked(text):
    """Cargo writes the packages of a lock file in the order of their names."""
    head, *packages = text.split("[[package]]\n")
    if not packages:
        return text
    packages[-1] = packages[-1].rstrip("\n") + "\n\n"
    done = []
    for package in packages:
        package = re.sub(r"(dependencies = \[\n)(.*?)(\n\])",
                         lambda m: m[1] + "\n".join(sorted(m[2].split("\n"))) + m[3], package, flags=re.S)
        name = re.search(r'name = "(.*?)"\nversion = "(.*?)"', package)
        done.append((name[1], [int(n) if n.isdigit() else n for n in re.split(r"[.+-]", name[2])], package))
    done.sort(key=lambda p: (p[0], [(isinstance(n, str), n) for n in p[1]]))
    return (head + "".join("[[package]]\n" + p for _, _, p in done)).rstrip("\n") + "\n"


# ---- GIT ----

def git(*args, data=None, env=None, text=True):
    done = subprocess.run(["git", *args], input=data, capture_output=True, env={**os.environ, **(env or {})}, check=False)
    if done.returncode:
        sys.exit(f"git {' '.join(args[:3])}: {done.stderr.decode(errors='replace').strip()}")
    return done.stdout.decode("utf-8", "surrogateescape") if text else done.stdout


class Blobs:
    """Reads many files of the repository through one git."""
    def __init__(self):
        self.reader = subprocess.Popen(["git", "cat-file", "--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)

    def read(self, sha):
        self.reader.stdin.write(sha.encode() + b"\n")
        self.reader.stdin.flush()
        size = int(self.reader.stdout.readline().split()[2])
        data = self.reader.stdout.read(size)
        self.reader.stdout.read(1)
        return data


def listed(tree):
    for entry in git("ls-tree", "-r", "-z", tree).split("\0")[:-1]:
        about, path = entry.split("\t", 1)
        mode, kind, sha = about.split()
        yield mode, kind, sha, path


def make_tree(rev, renamer, blobs):
    """The renamed tree of a commit, in the store of the repository."""
    entries, taken, lower = [], {}, {}
    for mode, kind, sha, path in listed(rev):
        to = new_path(path, renamer.agents)
        if to in taken or lower.get(to.lower(), to) != to:
            sys.exit(f"{path} and {taken.get(to) or lower[to.lower()]} would both be {to}")
        taken[to] = path
        lower[to.lower()] = to
        if kind == "blob" and mode != "120000":
            key = (sha, path)
            if key not in renamer.cache:
                data = blobs.read(sha)
                new = renamer.blob(path, data)
                renamer.cache[key] = sha if new == data else git("hash-object", "-w", "--stdin", data=new).strip()
            sha = renamer.cache[key]
        entries.append(f"{mode} {sha}\t{to}\0")
    index = os.path.join(git("rev-parse", "--absolute-git-dir").strip(), f"to-bunt-{os.getpid()}")
    env = {"GIT_INDEX_FILE": index}
    try:
        git("update-index", "-z", "--index-info", data="".join(entries).encode("utf-8", "surrogateescape"), env=env)
        return git("write-tree", env=env).strip()
    finally:
        if os.path.exists(index):
            os.remove(index)


def make_commits(span, renamer, blobs):
    """Jaxe's commits with our names, each on the one before, so that each has only its own change."""
    first, last = span.split("..")
    parent = git("commit-tree", make_tree(first, renamer, blobs), "-m", f"Jaxe {first} with our names", env={
        "GIT_AUTHOR_DATE": "2026-01-01T00:00:00Z", "GIT_COMMITTER_DATE": "2026-01-01T00:00:00Z",
        "GIT_AUTHOR_NAME": "to_bunt", "GIT_AUTHOR_EMAIL": "to_bunt@localhost",
        "GIT_COMMITTER_NAME": "to_bunt", "GIT_COMMITTER_EMAIL": "to_bunt@localhost"}).strip()
    for commit in git("rev-list", "--reverse", "--first-parent", f"{first}..{last}").split():
        name, mail, date, body = git("show", "-s", "--format=%an%x00%ae%x00%aI%x00%B", commit).rstrip("\n").split("\0")
        who = {"GIT_AUTHOR_NAME": name, "GIT_AUTHOR_EMAIL": mail, "GIT_AUTHOR_DATE": date}
        by = {f"GIT_COMMITTER_{k[11:]}": v for k, v in who.items()}
        said = f"{body.rstrip()}\n\n(cherry picked from commit {commit} of Jaxe)\n"
        parent = git("commit-tree", make_tree(commit, renamer, blobs), "-p", parent, data=said.encode(),
                     env={**who, **by}).strip()
        print(f"{parent[:12]} {commit[:12]} {body.splitlines()[0]}", file=sys.stderr)
    return parent


# ---- CHECK ----

def check(rev, renamer, blobs):
    """The names that are left in the renamed tree, each with its reason, and the texts of the keys."""
    tree = make_tree(rev, renamer, blobs)
    left, bad = collections.Counter(), []
    for _, kind, sha, path in listed(tree):
        if new_path(path, renamer.agents) != path:
            bad.append(f"{path}: the path")
        if why := stays(path, renamer.agents):
            left[why] += 1
            continue
        data = blobs.read(sha) if kind == "blob" else b""
        if b"\0" in data:
            if re.search(rb"jaxe|j\0a\0x\0e\0", data, re.I):
                bad.append(f"{path}: in a file that is no text")
            continue
        for at, line in enumerate(data.decode("utf-8", "replace").split("\n"), 1):
            for m in WORD.finditer(line):
                reason = next((w for p, w in WORDS for f in re.finditer(p, line) if f.start() <= m.start() < f.end()), None)
                if not reason and m[0] == "Jaxe":
                    reason = "Jaxe itself is meant: origin, credits, comparisons"
                if not reason and not renamer.agents and re.search(SKILL, line[max(0, m.start()):]):
                    reason = "a skill: --agents"
                if not reason and (there := [w for f, _, w in THERE if re.fullmatch(f, path)]):
                    reason = there[0]
                if not reason and renamer.base[0].fullmatch(path):
                    reason = "a name inside Jaxe's package"
                if reason:
                    left[reason] += 1
                else:
                    bad.append(f"{path}:{at}: {line.strip()[:160]}")
    print(f"renamed tree {tree}")
    for why, n in left.most_common():
        print(f"{n:6} {why}")
    files = {path: sha for _, _, sha, path in listed(rev)}
    changed = []
    if "crates/bunt-names/src/lib.rs" in files:
        table = blobs.read(files["crates/bunt-names/src/lib.rs"]).decode("utf-8").split("const CHANGED", 1)[1].split("];", 1)[0]
        text = r'"((?:[^"\\]|\\.)*)"'
        changed = [tuple(re.sub(r"\\(.)", r"\1", part) for part in pair) for pair in re.findall(rf"\(\s*{text},\s*{text},?\s*\)", table)]
    keyed = [path for path in files if KEYED.fullmatch(path)]
    for path in keyed:
        old = blobs.read(files[path]).decode("utf-8")
        if was(renamer.letters(old), changed) != was(old, changed):
            bad.append(f"{path}: would give another key")
        if "bunt" not in old.lower():
            continue
        plain = re.sub(f"(?:{renamer.words.pattern})|(?:{ORIGIN.pattern})", "", old)
        plain = functools.reduce(lambda text, pair: text.replace(pair[0], ""), changed, plain)
        if "bunt" in plain.lower() and "jaxe" in plain.lower() and not path.endswith("/key_sources.rs"):
            bad.append(f"{path}: says our name where the key of Jaxe's file has it too")
    print(f"{len(keyed):6} texts that keys are made from give the same key under both names")
    again = make_tree(tree, renamer, blobs)
    if again != tree:
        bad.append(f"a second run changes the tree again: git diff {tree} {again}")
    if bad:
        print(*bad, sep="\n")
        sys.exit(f"{len(bad)} places are not as they should be")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--check", nargs="?", const="HEAD", metavar="REV")
    parser.add_argument("--tree", metavar="REV")
    parser.add_argument("--commits", metavar="A..B")
    parser.add_argument("--agents", action="store_true")
    args = parser.parse_args()
    renamer, blobs = Renamer(args.agents), Blobs()
    if args.check:
        check(args.check, renamer, blobs)
    elif args.tree:
        print(make_tree(args.tree, renamer, blobs))
    elif args.commits:
        print(make_commits(args.commits, renamer, blobs))
    else:
        if git("status", "--porcelain", "--untracked-files=no").strip():
            sys.exit("Commit or put away your changes first.")
        git("read-tree", "-u", "--reset", make_tree("HEAD", renamer, blobs))
        print(git("diff", "--cached", "--shortstat").strip())


if __name__ == "__main__":
    main()
