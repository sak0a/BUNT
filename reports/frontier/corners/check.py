"""Evaluate just the straight-line slice from a dynamic input to final EmitIndices."""
import random
import re
import subprocess as sp


def require(ok, message):
    if not ok:
        raise ValueError(message)


def parse(text):
    body = text.split("define void @main() {")[1].split("\n}")[0]
    loads = re.findall(r"(%\d+) = call %dx.types.CBufRet.i32 @dx.op.cbufferLoadLegacy.i32", body)
    require(len(loads) == 1, "expected one dynamic root value")
    root, = re.findall(r"(%\d+) = extractvalue %dx.types.CBufRet.i32 " + loads[0] + r", 0\b", body)
    calls = re.findall(r"call void @dx.op.emitIndices\(i32 169, i32 %\d+, (.*?)\)", body)
    require(len(calls) == 2 and calls[0] == "i32 0, i32 0, i32 0", "initial cull changed")
    result = re.findall(r"i32 (%\d+)", calls[1])
    require(len(result) == 3, "expected three dynamic indices")
    definitions = dict(re.findall(r"^  (%\d+) = (.*)$", body, re.M))
    ops = {}

    def visit(var):
        if var == root or var in ops or not var.startswith("%"):
            return
        stmt = definitions[var]
        match = re.fullmatch(r"(and|lshr|or|icmp (?:slt|uge|ne)) i(?:32|1) (%\d+), (%?\-?\d+)", stmt)
        if not match:
            match = re.fullmatch(r"(select) i1 (%\d+), i32 0, i32 (%\d+)", stmt)
        require(match, f"unexpected operation {stmt}")
        op, left, right = match.groups()
        visit(left)
        visit(right)
        ops[var] = op, left, right if right.startswith("%") else int(right) & 0xffffffff

    for var in result:
        visit(var)

    def evaluate(word):
        values = {root: word}
        for dst, (op, a, b) in ops.items():
            x, y = values[a], values.get(b, b)
            if op == "select":
                value = 0 if x else y
            elif op == "and":
                value = x & y
            elif op == "or":
                value = x | y
            elif op == "lshr":
                require(y < 32, "invalid shift")
                value = x >> y
            elif op == "icmp slt":
                value = (x ^ 0x80000000) < (y ^ 0x80000000)
            elif op == "icmp uge":
                value = x >= y
            elif op == "icmp ne":
                value = x != y
            else:
                raise ValueError(op)
            values[dst] = value
        return tuple(values[v] for v in result)
    return len(ops), evaluate


def words(limit):
    rng = random.Random(253)
    for flags in range(4):
        for slot in (0, 10, 20):
            for value in range(1024):
                yield (flags << 30) | (value << slot)
    for _ in range(2048):
        yield rng.getrandbits(32)
        live = sum(rng.randrange(limit) << shift for shift in (0, 10, 20))
        yield live
        yield live | (rng.getrandbits(32) & 0xe0080200)


def verify(before, after, edges):
    field = 511 if edges else 1023
    for maximum, lanes in ((128, 128), (192, 128), (64, 64), (96, 128)):
        name = f"{maximum}-{lanes}.dxil"
        limit = min(maximum, lanes)
        fallback = limit == 96
        paths = [before / name, after / name]
        require((paths[0].read_bytes() == paths[1].read_bytes()) == fallback, name)
        functions = []
        for path in paths:
            sp.run(["dxv", path], check=True)
            text = sp.check_output(["dxc", "-dumpbin", path], text=True)
            path.with_suffix(".ll").write_text(text)
            functions.append(parse(text))
        (n, original), (m, packed) = functions
        require(n == 15 and m == (15 if fallback else 8), (name, n, m))
        total = 0
        for word in words(limit):
            triangle = tuple((word >> shift) & field for shift in (0, 10, 20))
            expected = (0, 0, 0) if word >= 2**31 or max(triangle) >= limit else triangle
            require(original(word) == packed(word) == expected, (name, field, word))
            total += 1
        print(f"edges={edges} {name} {n} -> {m} DXIL ops, {total} inputs OK")
