"""Offline census of one compute shader's DXIL: which buffer reads inside its loops could be staged once per group?

    python3 -B audit.py [--dxc PATH] shader.dxil ...      a container (needs dxc to disassemble) or a dxc listing

Prints counts and a verdict, never code, names, hashes or addresses. The verdict is one of
    refused   the listed conditions fail or are not proved
    empty     every loop is free of reads that all lanes repeat from one unchanging address
    open      some reads qualify. The printed obligations are not visible in DXIL and stay with the reviewer
It never says that staging helps. Operations and control flow that it does not know count against the shader.
Rows of the user data, b0 in space 0, are counted apart: those are root constants, not memory to read again.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

import flow

sys.setrecursionlimit(max(sys.getrecursionlimit(), 50000))      # long chains of single assignments

DISPATCH, GROUP, LANE = 0, 1, 2        # the widest scope in which a value is proved to be one and the same
PURE = {"unary", "unaryBits", "binary", "binaryWithCarryOrBorrow", "binaryWithTwoOuts", "tertiary", "quaternary",
        "isSpecialFloat", "dot2", "dot3", "dot4", "bitcastI32toF32", "bitcastF32toI32", "bitcastI16toF16",
        "bitcastF16toI16", "legacyF16ToF32", "legacyF32ToF16", "splitDouble", "makeDouble", "createHandleFromBinding",
        "createHandleFromHeap", "annotateHandle", "getDimensions"}
ROWS = {"cbufferLoadLegacy", "cbufferLoad"}
LOADS = {"rawBufferLoad", "rawBufferVectorLoad", "bufferLoad"} | ROWS
BUFFER_WRITES = {"rawBufferStore", "rawBufferVectorStore", "bufferStore", "bufferUpdateCounter"}
ATOMICS = {"atomicBinOp", "atomicCompareExchange"}
IMAGES = range(1, 10)                  # resource kinds with texels
# Known to change nothing that another lane or the constants could see. The rest of the known ones are above.
HARMLESS = PURE | LOADS | {
    "threadId", "groupId", "threadIdInGroup", "flattenedThreadIdInGroup", "createHandle", "createHandleForLib",
    "textureLoad", "textureGather", "textureGatherCmp", "textureGatherRaw", "sample", "sampleBias", "sampleLevel",
    "sampleGrad", "sampleCmp", "sampleCmpLevelZero", "sampleCmpLevel", "sampleCmpBias", "sampleCmpGrad", "calculateLOD",
    "checkAccessFullyMapped", "texture2DMSGetSamplePosition", "waveIsFirstLane", "waveGetLaneIndex", "waveGetLaneCount",
    "waveAnyTrue", "waveAllTrue", "waveActiveAllEqual", "waveActiveBallot", "waveReadLaneAt", "waveReadLaneFirst",
    "waveActiveOp", "waveActiveBit", "wavePrefixOp", "waveAllOp", "wavePrefixBitCount", "waveMatch", "waveMultiPrefixOp",
    "waveMultiPrefixBitCount", "quadReadLaneAt", "quadOp", "quadVote", "dot2AddHalf", "dot4AddPacked", "pack4x8",
    "unpack4x8", "allocateRayQuery"}
HOST_TABLES = range(252, 256)          # is_host_table_read in crates/jaxe-shader/src/emit/bitcode/opt.rs, space 1
SYNC, SHARED_FENCE = 1, 8              # bits of a barrier's mode


class Shader:
    def __init__(self, text):
        bodies = re.findall(r"^define void @[^\n]*\{\n(.*?)^\}", text, re.S | re.M)
        if len(bodies) != 1:
            raise ValueError("expected one entry point")
        head = re.search(r"NumThreads=\((\d+),(\d+),(\d+)\)", text)
        if not head:
            raise ValueError("not a compute shader")
        self.threads = int(head[1]) * int(head[2]) * int(head[3])
        wave = re.search(r"WaveSize=(\d+)", text)
        self.wave = int(wave[1]) if wave else 0
        self.shared_bytes = int((re.search(r"NumBytesGroupSharedMemory: (\d+)", text) or [0, 0])[1])
        self.blocks, self.defs, self.home = {"0": []}, {}, {}
        block, held = "0", ""
        for line in bodies[0].splitlines():
            line = held + line
            held = ""
            if m := re.match(r"; <label>:(\d+)|([-\w.$]+):", line):
                block = m[1] or m[2]
                if self.blocks == {"0": []}:
                    self.blocks = {}
                self.blocks[block] = []
                continue
            line = re.sub(r"\s+;.*$", "", line).strip()
            if not line:
                continue
            if line.startswith("switch") and "]" not in line:
                held = line + " "
                continue
            self.blocks[block].append(line)
            if m := re.match(r"%([-\w.$]+) = (.*)", line):
                self.defs[m[1]], self.home[m[1]] = m[2], block
        self.entry = next(iter(self.blocks))
        self.graph = {b: re.findall(r"label %([-\w.$]+)", rows[-1]) if rows else [] for b, rows in self.blocks.items()}
        for b, rows in self.blocks.items():
            if not rows or not re.match(r"(br|switch|ret|unreachable)\b", rows[-1]):
                raise ValueError("block without a known terminator")
        self.dom = flow.dominators(self.graph, self.entry)
        self.loops = flow.loops(self.graph, self.entry)
        self.returns = [b for b in self.dom if self.blocks[b][-1].startswith("ret")]
        self.memo, self.numbers, self.table = {}, {}, {}
        # Groupshared variables: name -> number of dwords, or 0 where the type is not a plain array or a scalar.
        self.shared = {}
        for m in re.finditer(r'^(@(?:"[^"]*"|[-\w.$]+)) = [^\n]*?addrspace\(3\) global ([^\n]*)', text, re.M):
            size = re.match(r"(?:\[(\d+) x (?:i32|float)\]|(i32|float))[ ,]", m[2] + " ")
            self.shared[m[1]] = (int(size[1] or 1) if size else 0)

    def reads(self, text):
        return [v for v in re.findall(r"%([-\w.$]+)", text) if v in self.defs]

    @staticmethod
    def call(text):
        m = re.search(r"\bcall \S+(?: \S+)?? @dx\.op\.(\w+)(?:\.\w+)*\(", text)
        return m[1] if m else None

    @staticmethod
    def arguments(text):
        """Top-level arguments of a call."""
        inner, depth, out, now = text[text.index("(", text.index("@")) + 1:text.rindex(")")], 0, [], ""
        for ch in inner:
            depth += (ch in "({[") - (ch in ")}]")
            if ch == "," and depth == 0:
                out.append(now.strip())
                now = ""
            else:
                now += ch
        return out + [now.strip()]

    @staticmethod
    def handle(line):
        """The first resource among the operands. A result in front of the call is not an operand."""
        m = re.search(r"%dx\.types\.Handle %([-\w.$]+)", line[line.index("@dx.op."):])
        return m[1] if m else None

    def slots(self, line):
        """(groupshared variable, its dwords that this load or store may touch), or None if that is not clear."""
        text, scalar = line, r"(?:i32|float) addrspace\(3\)\*"
        while not text.startswith("getelementptr") and (m := re.search(scalar + r" %([-\w.$]+)", text)):
            text = self.defs.get(m[1], "")
            if not re.match(rf"getelementptr\b|bitcast {scalar} \S+ to {scalar}", text):
                return None
        text = re.sub(rf"bitcast \({scalar} (.*) to {scalar}\)", r"\1", text)       # a float in an array of i32
        names = [n for n in re.findall(r'@"[^"]*"|@[-\w.$]+', text) if n in self.shared]
        if len(names) != 1 or not self.shared[names[0]] or "bitcast (" in text:
            return None
        size, rest = self.shared[names[0]], text[text.index(names[0]) + len(names[0]):]
        at = re.match(r", i32 0, i32 (\d+|%[-\w.$]+)(?=[),]|\s*$)", rest)
        if not at:
            return (names[0], {0}) if size == 1 and not rest.startswith(", i") else None
        return names[0], {int(at[1])} if at[1].isdigit() else set(range(size))

    def kind(self, handle):
        """(resource kind, writable) of a handle, or None if its annotation cannot be found."""
        text = self.defs.get(handle, "")
        if self.call(text) != "annotateHandle":
            return None
        word = int(re.search(r"ResourceProperties \{ i32 (-?\d+)", text)[1]) if "{ i32" in text else 0
        return word & 255, bool(word & 4096)

    def branch_scope(self, block):
        rows = self.blocks[block][-1]
        return max((self.scope(v) for v in self.reads(rows)), default=DISPATCH) if len(self.graph[block]) > 1 else 0

    def scope(self, value):
        if value in self.memo:
            return self.memo[value]
        self.memo[value] = LANE         # what a cycle gets
        text = self.defs[value]
        op = self.call(text)
        inner = lambda t=text: max((self.scope(v) for v in self.reads(t)), default=DISPATCH)
        if text.startswith("phi"):
            home = self.home[value]
            if home in self.loops or home not in self.dom:
                result = LANE
            else:
                # Same incoming values and same way in: look at every branch since the block's nearest dominator.
                above = max(self.dom[home] - {home}, key=lambda b: len(self.dom[b]))
                back = {b: [p for p in self.dom if b in self.graph[p]] for b in self.dom}
                between = flow.reachable(self.graph, above, home) & flow.reachable(back, home, None) - {home}
                result = max([inner()] + [self.branch_scope(b) for b in between])
        elif op == "groupId":
            result = GROUP
        elif op == "createHandleFromHeap" and self.arguments(text)[3].endswith("true"):
            result = LANE
        elif op in LOADS:
            result = inner() if self.readable(text) else LANE
        elif op in ("waveReadLaneFirst", "quadReadLaneAt"):
            result = inner()            # equal to its operand only where the operand is already one value
        elif op in PURE:
            result = inner()
        elif op is None and re.match(r"(add|sub|mul|[us]div|[us]rem|shl|[la]shr|and|or|xor|[if]cmp|select|trunc|[sz]ext|"
                                     r"f(add|sub|mul|div|rem|ptrunc|pext|pto[su]i)|[su]itofp|bitcast|extractvalue)\b",
                                     text):
            result = LANE if "undef" in text else inner()
        else:
            result = LANE
        self.memo[value] = result
        return result

    def readable(self, text):
        """The load goes through a view known to be read-only."""
        found = self.kind(self.reads(text)[0]) if self.reads(text) else None
        return found is not None and not found[1]

    def private(self, pointer):
        """The pointer leads into a lane's own local array."""
        text = self.defs.get(pointer, "")
        return text.startswith("alloca") or (text.startswith(("getelementptr", "bitcast")) and bool(self.reads(text))
                                             and self.private(self.reads(text)[0]))

    def binding(self, load):
        """(class, register, space) of the root binding that a load reads, or None: from the heap, a range, unknown."""
        text = self.defs.get(self.handle(self.defs[load]) or "", "")
        if self.call(text) == "annotateHandle":
            text = self.defs.get(self.handle(text) or "", "")
        m = self.call(text) == "createHandleFromBinding" and \
            re.search(r"ResBind \{ i32 (-?\d+), i32 (-?\d+), i32 (-?\d+), i8 (\d+) \}", text)
        return (int(m[4]), int(m[1]), int(m[3])) if m and m[1] == m[2] else None

    def host_table(self, load):
        found = self.binding(load)
        return found is not None and found[0] == 0 and found[1] in HOST_TABLES and found[2] == 1

    def user_data(self, load):
        return self.call(self.defs[load]) in ROWS and self.binding(load) == (2, 0, 0)

    def fixed_in(self, value, body, seen=None):
        """The value cannot change between passes of this loop, for one lane."""
        seen = {} if seen is None else seen
        if self.home[value] not in body:
            return True
        if value not in seen:
            seen[value] = False
            text, op = self.defs[value], self.call(self.defs[value])
            pure = op in PURE or op == "waveReadLaneFirst" or (op in LOADS and self.readable(text)) or \
                (op is None and not re.match(r"(phi|load|alloca|atomicrmw|cmpxchg|call)\b", text))
            seen[value] = pure and all(self.fixed_in(v, body, seen) for v in self.reads(text))
        return seen[value]

    def number(self, value):
        """Equal numbers: the same expression over the same leaves."""
        if value not in self.numbers:
            text = self.defs[value]
            self.numbers[value] = -len(self.numbers) - 1
            if not text.startswith("phi"):
                key = re.sub(r"%([-\w.$]+)", lambda m: f"#{self.number(m[1])}" if m[1] in self.defs else m[0], text)
                key = re.sub(r"\b(nuw|nsw|exact|fast) ", "", key)
                self.numbers[value] = self.table.setdefault(key, len(self.table))
        return self.numbers[value]

    def dwords(self, value):
        text = self.defs[value]
        if self.call(text) == "rawBufferLoad":
            return bin(int(self.arguments(text)[4].split()[-1]) & 15).count("1")
        used = {m[1] for t in self.defs.values() if (m := re.match(rf"extractvalue \S+ %{re.escape(value)}, (\d)", t))}
        return len(used - {"4"})


def census(text):
    s = Shader(text)
    rows = [(b, i, line) for b in s.dom for i, line in enumerate(s.blocks[b])]
    named = [(b, i, line, Shader.call(line)) for b, i, line in rows]
    out = {"threads": s.threads, "wave_size": s.wave, "returns": len(s.returns), "loops": len(s.loops),
           "buffer_writes": 0, "image_writes": 0, "unknown_effects": 0, "shared_bytes": s.shared_bytes,
           "shared_reads": 0, "shared_writes": 0, "group_barriers": 0, "other_barriers": 0, "first_lane_reads": 0}
    barriers, shared_reads, shared_writes = [], [], []
    for b, i, line, op in named:
        if op in ATOMICS or op in BUFFER_WRITES:
            found = s.kind(s.handle(line))
            image = op in ATOMICS and found is not None and found[0] in IMAGES
            out["image_writes" if image else "buffer_writes"] += 1
        elif op in ("textureStore", "textureStoreSample"):
            out["image_writes"] += 1
        elif op == "barrier":
            # Without the fence for groupshared memory a lane may still read the old value behind the barrier.
            whole = int(s.arguments(line)[1].split()[-1]) & (SYNC | SHARED_FENCE) == SYNC | SHARED_FENCE
            out["group_barriers" if whole else "other_barriers"] += 1
            if whole:
                barriers.append((b, i))
        elif op == "waveReadLaneFirst":
            out["first_lane_reads"] += 1
        elif op in ("barrierByMemoryType", "barrierByMemoryHandle"):
            out["other_barriers"] += 1
        elif op is not None:
            out["unknown_effects"] += op not in HARMLESS and not op.startswith("rayQuery_")
        elif "addrspace(3)" in line and re.match(r"(%\S+ = )?(load|store|atomicrmw|cmpxchg)\b", line):
            kind = re.match(r"(?:%\S+ = )?(\w+)", line)[1]
            out["shared_reads" if kind == "load" else "shared_writes"] += 1
            (shared_reads if kind == "load" else shared_writes).append((b, i, line, kind))
        elif re.match(r"(%\S+ = )?(atomicrmw|cmpxchg|store|fence|invoke)\b", line):
            out["unknown_effects"] += not (line.startswith("store") and s.reads(line) and s.private(s.reads(line)[-1]))
        elif re.search(r"\bcall\b(?! void @llvm\.lifetime\.)", line):
            out["unknown_effects"] += 1

    def always(block):
        return all(block in s.dom[r] for r in s.returns)

    loads = [v for v, t in s.defs.items() if s.call(t) in LOADS and s.home[v] in s.dom]
    user_data = {v for v in loads if s.user_data(v)}
    unconditional = {s.number(v) for v in loads if always(s.home[v])}
    out["loop"], staged = [], {}
    for header, body in s.loops.items():
        inside = [v for v in loads if s.home[v] in body and v not in user_data]
        row = dict.fromkeys(("reads", "writable_view", "moving", "unproved", "fixed", "fixed_dwords",
                             "fixed_distinct_dwords", "fixed_host_tables", "fixed_constant_rows", "fixed_typed",
                             "fixed_also_before_loop", "fixed_not_unconditional"), 0)
        row["user_data_rows"] = sum(s.home[v] in body for v in user_data)
        # A read above every jump back and every way out runs whenever the loop does: a compiler may move it itself.
        ends = [p for p in body if header in s.graph[p] or set(s.graph[p]) - body]
        before = {s.number(v) for v in loads if s.home[v] in s.dom[header] and s.home[v] not in body}
        distinct, every = {}, set()
        for v in inside:
            row["reads"] += 1
            if not s.readable(s.defs[v]):
                row["writable_view"] += 1
            elif s.scope(v) <= GROUP:
                size, n = s.dwords(v), s.number(v)
                row["fixed"] += 1
                row["fixed_dwords"] += size
                row["fixed_host_tables"] += s.host_table(v)
                row["fixed_constant_rows"] += s.call(s.defs[v]) in ROWS
                row["fixed_typed"] += s.call(s.defs[v]) == "bufferLoad"
                row["fixed_also_before_loop"] += n in before
                row["fixed_not_unconditional"] += n not in unconditional
                if all(s.home[v] in s.dom[t] for t in ends):
                    every.add(n)
                distinct[n] = staged[n] = size
            elif s.fixed_in(v, body):
                row["unproved"] += 1
            else:
                row["moving"] += 1
        row["fixed_distinct_dwords"] = sum(distinct.values())
        row["fixed_every_pass_dwords"] = sum(distinct[n] for n in every)
        row["nested"] = sum(header in other for h, other in s.loops.items() if h != header)
        out["loop"].append(row)
    out["loop"].sort(key=lambda r: (-r["fixed_dwords"], -r["reads"]))
    out["distinct_dwords"] = sum(staged.values())

    refused = []
    if out["buffer_writes"]:
        refused.append("a buffer write or atomic may alias the constants")
    if out["unknown_effects"]:
        refused.append("an instruction with unknown side effects")
    if 4 * out["distinct_dwords"] + s.shared_bytes > 32768:
        refused.append("more than 32 KiB of groupshared memory")
    if barriers or shared_reads or shared_writes:
        # Existing groupshared code, or a staging to check: the one shape accepted is store, one barrier, load.
        if len(barriers) != 1:
            refused.append("groupshared memory without exactly one group barrier")
        else:
            (at, index), = barriers
            if not always(at):
                refused.append("a lane can leave without reaching the barrier")
            if any(at in body for body in s.loops.values()):
                refused.append("the barrier is in a loop")
            after = lambda b, i: (b == at and i > index) or (b != at and at in s.dom[b])
            if not all(after(b, i) for b, i, _, _ in shared_reads):
                refused.append("a groupshared read is not behind the barrier")
            if any(kind != "store" for _, _, _, kind in shared_writes):
                refused.append("groupshared atomics")
            stored = {}
            for _, _, line, _ in shared_writes:
                name, at_ = s.slots(line) or (None, set())
                if len(at_) == 1:
                    stored.setdefault(name, set()).update(at_)
            if not all(found and found[1] <= stored.get(found[0], set())
                       for found in (s.slots(line) for _, _, line, _ in shared_reads)):
                refused.append("a groupshared read of a dword that is not proved to be stored")
            for b, i, line, _ in shared_writes:
                if after(b, i) or at in flow.reachable(s.graph, at) & flow.reachable(s.graph, b) and \
                        b in flow.reachable(s.graph, at) and b != at:
                    refused.append("a groupshared write behind the barrier")
                elif any(s.scope(v) > GROUP for v in s.reads(line)):
                    refused.append("lanes may store different values or places")
                elif b not in s.dom[at]:
                    refused.append("a groupshared write that some lanes skip")
    out["refused"] = sorted(set(refused))
    out["verdict"] = "refused" if refused else "open" if staged else "empty"
    out["obligations"] = [] if out["verdict"] != "open" else [
        "nothing else writes this memory while the dispatch runs (other queue, copy, CPU)",
        *(["image writes do not share memory with the constants"] if out["image_writes"] else []),
        *(["reads that some lanes or tiles never make today are in bounds for all of them"]
          if any(r["fixed_not_unconditional"] for r in out["loop"]) else []),
        *(["a compiler may itself move the fixed_every_pass_dwords in front of the loop. Look at its result"]
          if any(r["fixed_every_pass_dwords"] for r in out["loop"]) else []),
        "the group shape, the wave size declaration, the clamps and the loop guards stay"]
    return out


def listing(path, dxc):
    data = Path(path).read_bytes()
    if data[:4] in (b"DXBC", b"BC\xc0\xde"):
        return subprocess.run([dxc, "-dumpbin", str(path)], check=True, capture_output=True, text=True).stdout
    return data.decode()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--dxc", default="dxc")
    p.add_argument("files", nargs="+")
    a = p.parse_args()
    for number, path in enumerate(a.files):
        print(json.dumps({"input": number, **census(listing(path, a.dxc))}, indent=1))


if __name__ == "__main__":
    main()
