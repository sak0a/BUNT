"""Derive forms of the public class 4 replacement from the file in the tree, and synthetic inputs to run them on.
No copy of the file is kept. This says something about class 4 and nothing about any other class.

shipped   as the file is: 247 dwords in march_k, stored by every lane before one barrier
register  the same values in per-lane locals, no groupshared memory and no barrier
ordinary  each use recomputes its own slice of the prologue: list word, shift word, bounds and load, where it is used
constants ordinary for the view slots, shipped for the rest
The bounds, clamps and arithmetic are the file's own statements in every form. Only where they run differs.
"""
import array
import random
import re
import struct

FILE = "shaders/replace/7c1419b5888b6d38.compute.hlsl"
FORMS = ("shipped", "register", "ordinary", "constants")
DECLARE = "groupshared uint march_k[247];\n"
BARRIER = "    GroupMemoryBarrierWithGroupSync();\n"
ROOT = re.compile(r"^cbuffer UserData : register\(b0, space0\) \{ uint4 ud\[2\]; \};.*\n", re.M)


def parts(text):
    """(before, prologue lines, after), after checking the shape that every derivation relies on."""
    start = "void comp_main()\n{\n"
    if not (text.count(start) == text.count(DECLARE) == text.count(BARRIER) == 1 and len(ROOT.findall(text)) == 1):
        raise ValueError("the class 4 file has changed shape")
    before, rest = text.split(start)
    prologue, after = rest.split(BARRIER)
    # A 32-byte push constant block is the closest Vulkan has to the root constants of the DXIL form.
    before = ROOT.sub(lambda m: "#ifdef __spirv__\nstruct Root { uint4 ud[2]; };\n[[vk::push_constant]] "
                      "ConstantBuffer<Root> root;\n#define ud root.ud\n#else\n" + m[0] + "#endif\n", before)
    return before, [x for x in prologue.splitlines() if x.strip() and not x.strip().startswith("//")], after


def slices(lines):
    """({index: value expression}, {name: (statement, names it reads)})"""
    values, names = {}, {}
    for line in lines:
        if m := re.fullmatch(r"\s+march_k\[(\d+)\] = (.*);", line):
            if int(m[1]) in values:
                raise ValueError("a dword is stored twice")
            values[int(m[1])] = m[2]
        elif m := re.fullmatch(r"\s+(?:precise )?\w+ (p_\d+) = (.*);", line):
            if m[1] in names:
                raise ValueError("a name is defined twice")
            names[m[1]] = (line.strip(), re.findall(r"\bp_\d+\b", m[2]))
        else:
            raise ValueError("unexpected prologue statement")
    if sorted(values) != list(range(247)):
        raise ValueError("not 247 dwords")
    return values, names


def needs(names, expression):
    """Statements that `expression` depends on, in the file's order."""
    seen, todo = set(), re.findall(r"\bp_\d+\b", expression)
    while todo:
        n = todo.pop()
        if n not in seen:
            seen.add(n)
            todo += names[n][1]
    return [text for n, (text, _) in names.items() if n in seen]


def is_slot(expression):
    return re.fullmatch(r"min\(asuint\(asfloat\(table_lists\.Load<uint>\(.*\)\)\), 999999u\)", expression) is not None \
        and "heap_bab" not in expression


def derive(text, form):
    before, lines, after = parts(text)
    values, names = slices(lines)
    uses = [int(n) for n in re.findall(r"march_k\[(\d+)\]", after)]
    if set(uses) != set(values) or after.count("march_k") != len(uses):
        raise ValueError("march_k is indexed by something that is not a literal")
    head = before + "void comp_main()\n{\n"
    if form == "shipped":
        return head + "\n".join(lines) + "\n" + BARRIER + after
    if form == "register":              # one local each: DXC keeps a local array of this size as an array
        body = "\n".join(re.sub(r"^\s+march_k\[(\d+)\]", r"    uint kept_\1", x) for x in lines)
        return head.replace(DECLARE, "") + body + "\n" + re.sub(r"march_k\[(\d+)\]", r"kept_\1", after)
    local = {n for n, e in values.items() if form == "ordinary" or is_slot(e)}
    functions = []
    for n in sorted(local):
        body = "".join(f"    {s}\n" for s in needs(names, values[n]))
        functions.append(f"uint use_{n}()\n{{\n{body}    return {values[n]};\n}}\n")
    after = re.sub(r"march_k\[(\d+)\]", lambda m: f"use_{m[1]}()" if int(m[1]) in local else m[0], after)
    kept = [(n, e) for n, e in values.items() if n not in local]
    prologue = [f"    march_k[{n}] = {e};" for n, e in kept]
    if kept:
        prologue = [f"    {s}" for s in needs(names, " ".join(e for _, e in kept))] + prologue + [BARRIER.rstrip()]
    else:
        head = head.replace(DECLARE, "")
    return head.replace("void comp_main()", "".join(functions) + "void comp_main()") + "\n".join(prologue) + "\n" + after


def counted(text):
    """For the test runs only: the target that receives zeros gets the march passes and shadow line steps instead."""
    changes = ((r"(\n\s+)(_1649 = asfloat\(_1631\);)", r"\1++passes; \2", 1),
               (r"(\n\s+)(if \(_5\d+ < 4096u\))", r"\1++steps; \2", 2),
               (r"= 0\.0f\.xxxx;", "= float4(passes, steps, 0.0f, 1.0f);", 1),
               (r"static uint _235;", "static uint _235, passes, steps;", 1),
               (r"void comp_main\(\)\n\{\n", "void comp_main()\n{\n    passes = steps = 0;\n", 1))
    for old, new, times in changes:
        text, n = re.subn(old, new, text)
        if n != times:
            raise ValueError("the class 4 file has changed shape")
    return text


def corruptible(text):
    """For the test runs only: flips the bits ud[0].y of dword ud[0].x - 1 behind the barrier."""
    return text.replace(BARRIER, BARRIER + "    if (ud[0].x != 0u && all(gl_LocalInvocationID == 0u)) "
                        "march_k[ud[0].x - 1u] ^= ud[0].y;\n" + BARRIER)


def corruptions(text):
    """{index: bits to flip}: the other view for a descriptor slot, a visible change for a value."""
    values, names = slices(parts(text)[1])
    return {n: 1 if is_slot(e) or (e in names and is_slot(names[e][0].split(" = ", 1)[1][:-1])) else 0x00400001
            for n, e in values.items()}


TABLES = {"157": 0x1000, "96": 0x3000}      # byte places of the two tables in the list


def views(text):
    """{list index: resource type} for every view that the shipped file reads through its tables."""
    _, lines, after = parts(text)
    values, names = slices(lines)
    define = {n: s for n, (s, _) in names.items()} | {f"march_k[{n}]": e for n, e in values.items()}
    define.update({m[1]: m[0] for m in re.finditer(r"\b(_\d+) = ([^;\n]*);", after)})
    code = "\n".join(lines) + after
    found, depth_views = {}, set()
    for m in re.finditer(r"heap_(\w+)\(", code):
        end, level = m.end(), 1
        while level:
            level += {"(": 1, ")": -1}.get(code[end], 0)
            end += 1
        text_, seen = code[m.end():end - 1], set()
        while new := set(re.findall(r"\bp?_\d+\b|march_k\[\d+\]", text_)) & set(define) - seen:
            seen |= new
            text_ += " ".join(define[n] for n in new)
        places = {TABLES[a] + int(b or 0) >> 5 for a, b in re.findall(r"\bp?_(157|96)(?: \+ (\d+)u\))? >> 5u", text_)}
        if len(places) != 1:
            raise ValueError("a view without one table entry")
        place, = places
        kind = {"bab": "raw", "buf": "texel"}.get(m[1], m[1])
        if found.setdefault(place, kind) != kind:
            raise ValueError("one table entry, two types")
        if code[end:].startswith(".SampleCmp"):
            depth_views.add(place)
    return {p: "depth" if p in depth_views else k for p, k in found.items()}


SCENES = (47, 45, 26, 6, 11, 23)            # picked by hand from 60 for the dwords they reach


def write_case(text, seed, folder, name):
    """Synthetic scene: random constants and small random textures. Returns (case file, output names)."""
    r, kinds = random.Random(seed), views(text)
    groups, width, height = 8, 32, 8
    files, records, out, lists = {}, [], [], {}

    def floats(n, low=0.0, high=1.0):
        return array.array("f", (r.uniform(low, high) for _ in range(n))).tobytes()
    for number, (place, kind) in enumerate(sorted(kinds.items())):
        slot = 2 * number + 16
        lists[place] = slot
        file = f"{name}.{slot}"
        if kind == "raw":
            top = r.choice((0.02, 1.0, 1.0, 2.0))
            data = bytearray(floats(1100, 0.0, top))
            if place == TABLES["157"] + 3232 >> 5:
                data[2416:2424] = struct.pack("<2I", 2, 3)              # tiles before this part: 2 * 3 * 4
                data[432:440] = struct.pack("<2f", 1 / 64, 1 / 16)      # pixel to texture coordinate
                data[1048:1052] = struct.pack("<f", r.uniform(0.0, 0.05))
                data[2568:2572] = struct.pack("<f", 1000.0)            # how far the shadow lines are followed
                data[2400 + 12:2400 + 16] = struct.pack("<I", r.getrandbits(32))
            if place == TABLES["157"] + 288 >> 5:
                data[900:908] = struct.pack("<2I", 16, 16)
            for which in (slot, slot + 1):              # the odd slot is a second view for corrupted slots
                files[f"{name}.{which}"] = bytes(data) if which == slot else floats(1100)
                records.append(f"raw {which} {name}.{which}")
        elif kind == "texel":
            tiles = [y << 8 | x for y in range(height // 4) for x in range(width // 8)]
            files[file] = struct.pack(f"<{24 + groups}I", *[0] * 24, *tiles)
            records.append(f"texel {slot} r32f {file}")
        elif kind.startswith("rw"):
            size = (width, height, 1) if kind == "rwtex2d" else (width // 3 + 1, height // 3 + 1, 68)
            for which in (slot, slot + 1):
                files[f"{name}.{which}"] = floats(4 * size[0] * size[1] * size[2], 5.0, 6.0)
                records.append(f"storage {which} {'3d' if size[2] > 1 else '2d'} rgba32f {size[0]} {size[1]} {size[2]} 1 "
                               f"{name}.{which} {name}.{which}.out")
                out.append(f"{name}.{which}.out")
        else:
            shape, layers = {"tex2d": (32, 16, 1), "depth": (32, 16, 1), "tex2darr": (64, 64, 1), "tex1d": (32, 1, 1),
                             "tex3d": (8, 8, 8)}[kind], 1
            texels, form = shape[0] * shape[1] * shape[2], "d32f" if kind == "depth" else "rgba32f"
            for which in (slot, slot + 1):
                files[f"{name}.{which}"] = floats(texels * (1 if kind == "depth" else 4), 0.0, r.choice((1.0, 1.0, 3.0)))
                records.append(f"sampled {which} {dict(tex2darr='2darr', tex1d='1d', tex3d='3d').get(kind, '2d')} {form} "
                               f"{shape[0]} {shape[1]} {shape[2]} {layers} {name}.{which}")
    size = max(lists) + 1
    files[f"{name}.252"] = struct.pack(f"<{size}I", *(lists.get(i, 0) for i in range(size)))
    files[f"{name}.253"] = bytes(4 * 1024)
    records += [f"list 252 {name}.252", f"list 253 {name}.253", f"dispatch {groups} 1 1",
                f"push 0 0 0 0 {TABLES['157']} {TABLES['96']} 0 0"]
    for file, data in files.items():
        (folder / file).write_bytes(data)
    path = folder / f"{name}.case"
    path.write_text("\n".join(records) + "\n")
    return path, out
