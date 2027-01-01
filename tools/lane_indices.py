"""Find heap indices that differ between the lanes of a wave and are not marked for it.

A shader that takes a view from the heap by an index of its own lane must say so
(NonUniformResourceIndex). Without the mark an AMD driver reads one lane's descriptor for every lane
of the wave. The mark can also get lost in the compiler: dxc makes one handle of the same index in two
branches, and the joined handle has none. So this reads the compiled containers, not the source:

    python -B tools/lane_indices.py --dxc dxc target/shader-replace

It lists each container with an unmarked index that can differ and ends with status 1 if there is one.
An index is taken to differ if it comes from the lane's or thread's number, an atomic operation or a
ray query, if it is chosen by a branch or select on such a value, or if it leaves a loop whose lanes
leave it at different passes. A value that is one slot on some paths and 0 on the others is counted
apart ("one slot or none"): lanes without a slot do not reach the read, and the lanes that do agree.
"""
import argparse
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

NAME = re.compile(r"%[\w.]+")
OP = re.compile(r"@dx\.op\.[\w.]+\(i32 (\d+)")
# DXIL operations with a value of each lane's own, and those with one for the whole wave.
OWN = {4, 78, 79, 88, 89, 90, 91, 93, 95, 96, 111, 120, 121, 122, 123, 137} | set(range(178, 216))
WHOLE = {94, 110, 112, 113, 114, 115, 116, 118, 119, 135, 136, 155, 156}
READ_LANE = 117
PURE = ("add", "sub", "mul", "and", "or ", "xor", "shl", "lshr", "ashr")


def code_of(text):
    """Operation number of the DXIL call in `text`, or 0."""
    hit = OP.search(text)
    return int(hit[1]) if hit else 0


def blocks_of(text):
    """The lines of `main` by block, in the listing's order (`dxc -dumpbin`)."""
    start = text.index("\n", text.index("define void @main"))
    body = text[start:text.index("\n}", start)]
    blocks, name = {"0": []}, "0"
    for line in body.split("\n")[1:]:
        label = re.match(r"; <label>:(\d+)", line)
        if label:
            name = label[1]
            blocks[name] = []
            continue
        line = "" if line.startswith(";") else line.split("  ;")[0].strip()
        if not line:
            continue
        lines = blocks[name]
        if lines and lines[-1].startswith("switch") and "]" not in lines[-1]:
            lines[-1] += " " + line
        else:
            lines.append(line)
    return blocks


def dominators(order, before, root):
    """For each block the set, as bits, of the blocks on every path from `root` to it."""
    at = {b: i for i, b in enumerate(order)}
    every = (1 << len(order)) - 1
    dom = dict.fromkeys(order, every)
    dom[root] = 1 << at[root]
    changed = True
    while changed:
        changed = False
        for b in order:
            if b == root:
                continue
            bits = every
            for p in before[b]:
                bits &= dom[p]
            bits |= 1 << at[b]
            if bits != dom[b]:
                dom[b] = bits
                changed = True
    return dom, at


class Shader:
    def __init__(self, text):
        self.blocks = blocks_of(text)
        self.order = list(self.blocks)
        self.after, self.on = {}, {}
        for b, lines in self.blocks.items():
            last = lines[-1] if lines and lines[-1].startswith(("br", "switch")) else ""
            self.after[b] = list(dict.fromkeys(re.findall(r"label %(\w+)", last)))
            hit = re.match(r"(?:br i1|switch i\d+) (%[\w.]+)", last)
            if hit and len(self.after[b]) > 1:
                self.on[b] = hit[1]
        self.before = defaultdict(list)
        for b, nexts in self.after.items():
            for n in nexts:
                self.before[n].append(b)
        self.made, self.home, self.used = {}, {}, defaultdict(list)
        for b, lines in self.blocks.items():
            for line in lines:
                hit = re.match(r"(%[\w.]+) = (.*)", line)
                if hit:
                    self.made[hit[1]], self.home[hit[1]] = hit[2], b
        for v, text in self.made.items():
            for o in set(NAME.findall(self.operands(text))):
                if o in self.made:
                    self.used[o].append(v)
        self.loops = self.find_loops()
        self.own, self.none = set(), set()
        self.spread()

    @staticmethod
    def operands(text):
        if text.startswith("phi"):
            return " ".join(re.findall(r"\[ ([^,]+), %\w+ \]", text))
        return text

    def find_loops(self):
        dom, at = dominators(self.order, self.before, "0")
        loops = defaultdict(set)
        for b in self.order:
            for head in self.after[b]:
                if dom[b] >> at[head] & 1:
                    body, todo = {head}, [b]
                    while todo:
                        x = todo.pop()
                        if x not in body:
                            body.add(x)
                            todo += self.before[x]
                    loops[head] |= body
        return list(loops.values())

    def varying(self, body):
        """Values made in a loop that are not the same in each of its passes."""
        todo = []
        for v, text in self.made.items():
            if self.home[v] in body:
                op = code_of(text)
                if (text.startswith(("phi", "atomicrmw", "cmpxchg")) or op in OWN or op in WHOLE - {94, 110}
                        or text.startswith("load") and "addrspace(3)" in text):
                    todo.append(v)
        out = set(todo)
        while todo:
            for u in self.used[todo.pop()]:
                if self.home[u] in body and u not in out:
                    out.add(u)
                    todo.append(u)
        return out

    def spread(self):
        todo, seen, left = [], set(), set()

        def mark(v):
            if v in self.made and v not in self.own:
                self.own.add(v)
                todo.append(v)

        branches = defaultdict(list)
        for b, v in self.on.items():
            branches[v].append(b)
        for v, text in self.made.items():
            if code_of(text) in OWN or text.startswith(("atomicrmw", "cmpxchg")):
                mark(v)
        order = self.reverse_postorder()
        while todo:
            v = todo.pop()
            for u in self.used[v]:
                op = code_of(self.made[u])
                if op in WHOLE:
                    continue
                if op == READ_LANE and not re.search(re.escape(v) + r"\)", self.made[u]):
                    continue  # the lane read from is the same for all
                mark(u)
            for b in branches.get(v, []):
                if b in seen:
                    continue
                seen.add(b)
                for join, ways in self.joins(b, order):
                    for line in self.blocks[join]:
                        hit = re.match(r"(%[\w.]+) = phi", line)
                        if hit and self.differs(hit[1], line, ways):
                            mark(hit[1])
                for i, body in enumerate(self.loops):
                    if b in body and i not in left and any(n not in body for n in self.after[b]):
                        left.add(i)
                        for x in self.varying(body):
                            for u in self.used[x]:
                                if self.home[u] not in body:
                                    mark(u)

    def differs(self, name, line, ways):
        """Whether the edges `ways` into a phi give it more than one value."""
        def value(v, deep=0):
            # By how it is made and not by name: dxc 1.9.2602 works a user data word out anew in each block.
            text = self.made.get(v, v)
            same = text.startswith(PURE + ("extractvalue",)) or code_of(text) == 59 or "dx.op.binary" in text
            return NAME.sub(lambda m: value(m[0], deep + 1), text) if same and deep < 8 else v

        given = {v for v, b in re.findall(r"\[ ([^,]+), %(\w+) \]", line) if b in ways}
        slots = given - {"0", "undef"}
        if slots != given and slots and slots <= self.made.keys() and len(set(map(value, slots))) == 1:
            self.none.add(name)
            return False
        return len(set(map(value, given))) > 1

    def reverse_postorder(self):
        order, seen, stack = [], {"0"}, [("0", iter(self.after["0"]))]
        while stack:
            b, nexts = stack[-1]
            for n in nexts:
                if n not in seen:
                    seen.add(n)
                    stack.append((n, iter(self.after[n])))
                    break
            else:
                order.append(b)
                stack.pop()
        return order[::-1]

    def joins(self, branch, order):
        """Blocks two ways out of `branch` reach apart from each other, where lanes that took
        different ways meet, each with the blocks they come from. Each block carries the way that
        reached it, or itself once two did."""
        way = {}

        def edges(b):
            """The ways into `b` by the block they come from; one that met here before is no other."""
            ways = {p: way[p] for p in self.before[b] if p in way and p != branch and way[p] != ("met", b)}
            if branch in self.before[b]:
                ways[branch] = ("out", b)
            return ways

        changed = True
        while changed:
            changed = False
            for b in order:
                ways = set(edges(b).values())
                if b == branch or not ways:
                    continue
                new = ("met", b) if len(ways) > 1 or way.get(b) == ("met", b) else ways.pop()
                if way.get(b) != new:
                    way[b] = new
                    changed = True
        for b in way:
            if way[b] == ("met", b):
                yield b, set(edges(b))

    def reaches(self, starts):
        """Every value made of one of `starts`."""
        out, todo = set(starts), list(starts)
        while todo:
            for u in self.used[todo.pop()]:
                if u not in out and code_of(self.made[u]) not in WHOLE:
                    out.add(u)
                    todo.append(u)
        return out

    def report(self):
        """(unmarked and different, one slot or none, marked, all) handles from the heap."""
        none, wrong, maybe, marked, count = self.reaches(self.none), [], 0, 0, 0
        for v, text in self.made.items():
            hit = re.search(r"createHandleFromHeap\(i32 218, i32 ([^,]+), i1 \w+, i1 (\w+)\)", text)
            if not hit:
                continue
            count += 1
            if hit[2] == "true":
                marked += 1
            elif hit[1] in self.own:
                wrong.append((v, hit[1], self.made[hit[1]][:80]))
            elif hit[1] in none:
                maybe += 1
        return wrong, maybe, marked, count


def main():
    args = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    args.add_argument("paths", nargs="+", type=Path, help="containers, or folders with them")
    args.add_argument("--dxc", default="dxc")
    args = args.parse_args()
    files = [f for p in args.paths for f in (sorted(p.rglob("*.dxil")) if p.is_dir() else [p])]
    if not files:
        sys.exit("no .dxil file found")
    bad = 0
    for f in files:
        run = subprocess.run([args.dxc, "-dumpbin", str(f)], capture_output=True, text=True)
        if run.returncode or "define void @main" not in run.stdout:
            sys.exit(f"{f}: not listed by dxc: {run.stderr.strip()[:200]}")
        wrong, maybe, marked, count = Shader(run.stdout).report()
        bad += len(wrong)
        if wrong or maybe:
            print(f"{f}: {count} handles, {marked} marked, {len(wrong)} unmarked that differ, "
                  f"{maybe} of one slot or none")
        for handle, index, text in wrong:
            print(f"    {handle} from {index} = {text}")
    print(f"{len(files)} containers, {bad} unmarked indices that differ")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
