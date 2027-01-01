"""What the threads did while the title loaded: reads the stacks that JAXE_STACKS wrote into the engine's log.

  python -I load_stacks.py <engine log with the stacks> [<the title's exe>]

With the exe a place is named by the function it is in (from its own table, nothing of it is printed but offsets).
Prints no path and no name of a user. A thread whose top frame lies in ntdll or win32u waits, or is in the heap.
"""
import bisect
import collections
import re
import struct
import sys

WAITS = ("ntdll.dll", "win32u.dll")


def functions(path):
    """The begin of each function in the exe, sorted."""
    with open(path, "rb") as file:
        data = file.read()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    sections, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    rva, size = struct.unpack_from("<II", data, pe + 24 + 112 + 3 * 8)
    for n in range(sections):
        at = pe + 24 + optional + n * 40
        length, begin, raw, offset = struct.unpack_from("<IIII", data, at + 8)
        if begin <= rva < begin + max(length, raw):
            start = offset + rva - begin
            entries = struct.iter_unpack("<III", data[start:start + size // 12 * 12])
            return sorted({e[0] for e in entries if e[0]})
    return []


def main():
    begins = functions(sys.argv[2]) if len(sys.argv) > 2 else []
    threads = collections.defaultdict(lambda: {"start": "", "name": "", "stacks": []})
    dumps, now = 0, None
    with open(sys.argv[1], encoding="utf-8", errors="replace") as file:
        for line in file:
            line = re.sub(r"\x1b\[[0-9;]*m", "", line)
            if re.match(r"jaxe: stacks of \d+ threads", line):
                dumps, now = dumps + 1, None
            elif m := re.match(r"  thread (\d+) \"(.*)\" start (\S+) ", line):
                now = threads[m[1]]
                now["name"], now["start"] = m[2], m[3]
                now["stacks"].append([])
            elif now is not None and (m := re.match(r"    #\d+\s+(\S+)", line)):
                now["stacks"][-1].append(m[1])
            elif line.strip():
                now = None
    if not dumps:
        sys.exit("no stacks in this log: was JAXE_STACKS set?")
    # (The engine maps the title as a library named after its hash.)
    frames = (f.partition("+")[0] for t in threads.values() for s in t["stacks"] for f in s)
    images = collections.Counter(m for m in frames if re.match(r"(?i)jaxe-image-|(?!jaxe|bunt).*\.exe$", m))
    title = images.most_common(1)[0][0] if images else "title"

    def place(frame):
        module, _, rva = frame.partition("+")
        if module != title or not rva:
            return frame
        at = int(rva, 16)
        if begins and (n := bisect.bisect_right(begins, at)):
            return f"title+{begins[n - 1]:#x}"
        return f"title+{at:#x}"

    def waits(stack):
        return not stack or stack[0].split("+")[0].lower() in WAITS

    print(f"{dumps} looks, {len(threads)} threads, the title is {'named' if title != 'title' else 'unknown'}")
    order = sorted(threads.items(), key=lambda t: -sum(not waits(s) for s in t[1]["stacks"]))
    chosen = [t for t in order if any(f.startswith(title + "+") for s in t[1]["stacks"] for f in s)][:14]
    for number, t in chosen:
        ran = [s for s in t["stacks"] if not waits(s)]
        print(f"\nthread {number} \"{t['name']}\" from {place(t['start'])}: seen {len(t['stacks'])}, running in {len(ran)}")
        for label, stacks in (("runs", ran), ("waits", [s for s in t["stacks"] if waits(s)])):
            found = collections.Counter()
            for s in stacks:
                own = [place(f) for f in s if f.startswith(title + "+")][:4]
                top = place(s[0]) if s else "?"
                found[" < ".join(([top] if not own or top != own[0] else []) + own)] += 1
            for where, count in found.most_common(7):
                print(f"  {label} {count:4}  {where}")


main()
