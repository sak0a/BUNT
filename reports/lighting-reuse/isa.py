"""Read RADV shader listings and statistics (ACO or LLVM backend) and count instructions, also inside loops."""
import re

from flow import depth, loops

STATS = {"SGPRs": "sgprs", "VGPRs": "vgprs", "Spilled SGPRs": "sgpr_spills", "Spilled VGPRs": "vgpr_spills",
         "Code size": "code", "LDS size": "lds", "Scratch size": "scratch", "Subgroups per SIMD": "waves",
         "Pre-Sched SGPRs": "sgpr_pressure", "Pre-Sched VGPRs": "vgpr_pressure"}
KINDS = (("smem", r"s_(buffer_)?load_"), ("vmem", r"t?buffer_load_|global_load_"), ("image", r"image_"),
         ("lds_load", r"ds_(read|load)"), ("lds_store", r"ds_(write|store)"), ("scratch_op", r"scratch_"),
         ("barrier", r"s_barrier(_signal_isfirst|_signal)?$|s_barrier$"), ("lane_spill", r"v_(read|write)lane"),
         ("first_lane", r"v_readfirstlane"))
WORDS = {"dword": 1, "dwordx2": 2, "dwordx3": 3, "dwordx4": 4, "dwordx8": 8, "dwordx16": 16}


def dwords(name):
    """32-bit words one lane (or, for a scalar load, the wave) receives."""
    two = 2 if "2addr" in name or re.search(r"(read|write)2", name) else 1
    if m := re.search(r"_[bui](32|64|96|128|256|512)(_|$)", name):
        return two * int(m[1]) // 32
    return two * WORDS.get(name.split("_")[-1], 1)


def is_branch(name):
    return name == "s_branch" or name.startswith("s_cbranch")


def listing(section, gfx):
    """[(mnemonic, [code words])] of the listing in one shader's section of the log."""
    # The IR above the listing prints no trailing machine words, so the pattern selects the listing.
    rows, owed = [], 0
    for m in re.finditer(r"^\s*(?:([a-z][a-z0-9_]+|\(invalid instruction\))[^\n]*?;\s*((?:[0-9a-fA-F]{8}\s?)+)"
                         r"|\(then repeated (\d+) times\))$", section, re.M):
        if m[3]:
            rows += [rows[-1]] * int(m[3])
            continue
        words = [int(w, 16) for w in m[2].split()]
        if owed == 0 and not m[1].startswith("("):
            rows.append((m[1], words))
            continue
        for word in words:                          # refused, or read out of step after a refused instruction
            if owed:
                rows[-1][1].append(word)
                owed -= 1
                continue
            name, size = rescue(word, gfx)
            rows.append((name, [word]))
            owed = size - 1
    if not rows or owed:
        raise ValueError("no complete listing")
    return rows


def rescue(word, gfx):
    """Name and length of an instruction that LLVM's disassembler refuses: chiefly those that use s[104:107], the
    last registers with VCC, for a descriptor. Kinds that did not occur are an error."""
    family, sizes = word >> 26, {0: "dword", 1: "dwordx2", 2: "dwordx4", 3: "dwordx8", 4: "dwordx16", 5: "dwordx3"}
    if family == 0b111101:
        op = word >> 13 & 63 if gfx == 12 else word >> 18 & 255
        group = 16 if gfx == 12 else 8
        if op % group in sizes and op < 2 * group:
            return ("s_buffer_load_" if op >= group else "s_load_") + sizes[op % group], 2
    if family == (0b110001 if gfx == 12 else 0b111000):
        op = word >> 14 & 255 if gfx == 12 else word >> 18 & (127 if gfx == 10 else 255)
        loads = {12: 1, 13: 2, 15: 3, 14: 4} if gfx == 10 else {20: 1, 21: 2, 22: 3, 23: 4}
        if op in loads:
            return f"buffer_load_b{32 * loads[op]}", 3 if gfx == 12 else 2
    if gfx == 12 and family in (0b111001, 0b110100):
        return "image_refused", 3
    if gfx < 12 and family == 0b111100:
        return "image_refused", 2 + (word >> 1 & 3 if gfx == 10 else word & 1)
    if word >> 25 == 0b0111111:
        return "v_refused", 2 if word & 511 == 255 else 1
    if word >> 30 == 0b10 and word >> 23 != 0b101111111:        # scalar arithmetic. SOPP, the branches, is an error
        literal = 255 in ((word & 255,) if word >> 23 == 0b101111101 else (word & 255, word >> 8 & 255))
        return "s_refused", 2 if literal else 1
    if gfx > 10 and family == 0b110101 and word >> 16 & 1023 in (0x360, 0x361):
        return ("v_readlane_b32", "v_writelane_b32")[word >> 16 & 1], 2
    raise ValueError(f"unknown instruction {word:08x}")


def patch_branches(code, blob):
    """The LLVM listing leaves branch offsets 0 and omits alignment padding. Read both from the binary in the
    pipeline cache, after checking that every other word is the same."""
    nop = 0xbf800000

    def follow(at):
        out = []
        for name, words in code:
            real = [int.from_bytes(blob[at + 4 * i:at + 4 * i + 4], "little") for i in range(len(words))]
            while real[0] == nop and words[0] != nop:
                out.append(("s_nop", [nop]))
                at += 4
                real = [int.from_bytes(blob[at + 4 * i:at + 4 * i + 4], "little") for i in range(len(words))]
            same = (real[0] ^ words[0]) >> 16 == 0 if is_branch(name) else real == words
            if name in ("s_mov_b32", "s_add_u32", "s_add_co_u32") and len(words) == 2 and words[1] == 0:
                same = real[0] == words[0]          # the linker fills in the address of constant data
            if not same:
                return None
            out.append((name, real))
            at += 4 * len(words)
        return out

    head = b"".join(w.to_bytes(4, "little") for w in code[0][1])
    at = blob.find(head)
    while at >= 0:
        if found := follow(at):
            return found
        at = blob.find(head, at + 4)
    raise ValueError("the binary does not match the listing")


def graph_of(code):
    at, starts = 0, []
    for _, words in code:
        starts.append(at)
        at += len(words)
    index = {a: i for i, a in enumerate(starts)}
    jump, leaders = {}, {0}
    for i, (name, words) in enumerate(code):
        if is_branch(name):
            offset = words[0] & 0xffff
            target = starts[i] + 1 + (offset - 0x10000 if offset & 0x8000 else offset)
            if target != at and target not in index:
                raise ValueError("branch into an instruction")
            jump[i] = index.get(target)      # None: the end of the program
            leaders.add(i + 1)
            if jump[i] is not None:
                leaders.add(jump[i])
        elif name == "s_endpgm":
            leaders.add(i + 1)
        elif name in ("s_setpc_b64", "s_swappc_b64"):
            raise ValueError("indirect jump")
    order = sorted(x for x in leaders if x < len(code))
    block = {}
    for a, b in zip(order, order[1:] + [len(code)]):
        block.update({i: a for i in range(a, b)})
    graph = {}
    for a, b in zip(order, order[1:] + [len(code)]):
        last = code[b - 1][0]
        out = [] if last in ("s_endpgm", "s_branch") or b == len(code) else [b]
        if b - 1 in jump and jump[b - 1] is not None:
            out.append(jump[b - 1])
        graph[a] = out
    return graph, block


def measure(section, gfx, blob=None):
    """All numbers of one shader. Keys with loop_ count static instructions inside at least one loop."""
    out = {}
    for label, key in STATS.items():
        m = re.findall(rf"^{re.escape(label)}: (\d+)$", section, re.M)
        if not m:
            raise ValueError(f"no statistic {label}")
        out[key] = int(m[-1])
    code = listing(section, gfx)
    if blob is not None:
        code = patch_branches(code, blob)
    graph, block = graph_of(code)
    inside = depth(loops(graph, 0))
    out["loops"], out["instructions"], out["loop_instructions"] = len(loops(graph, 0)), 0, 0
    for kind, _ in KINDS:
        for prefix in ("", "loop_"):
            out[prefix + kind] = 0
    for prefix in ("", "loop_"):
        for kind in ("smem", "vmem", "lds_load"):
            out[f"{prefix}{kind}_dw"] = 0
    for i, (name, _) in enumerate(code):
        places = ("", "loop_") if inside.get(block[i]) else ("",)
        for prefix in places:
            out[prefix + "instructions"] += 1
            for kind, pattern in KINDS:
                if re.match(pattern, name):
                    out[prefix + kind] += 1
                    if f"{prefix}{kind}_dw" in out:
                        out[f"{prefix}{kind}_dw"] += dwords(name)
                    break
    return out


def split(log):
    """path -> section, for the marks the harness prints before each shader."""
    parts = re.split(r"^@@ (.+)$", log, flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))
