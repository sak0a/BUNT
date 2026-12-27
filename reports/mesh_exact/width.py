"""Screen BUNT SM 6.6 dxc -dumpbin listings. Static widths cannot prove slot coverage."""
import argparse
import hashlib
import json
from pathlib import Path
import re


def require(ok, why):
    if not ok:
        raise ValueError(why)


def inspect(text):
    # Follow entry metadata. An unrelated node can have exactly the same shape.
    lines = text.splitlines()
    nodes = {}
    for line in lines:
        if line.startswith("!"):
            name, sep, body = line.partition(" = ")
            require(sep and name not in nodes, "duplicate or malformed metadata")
            nodes[name] = body

    def read(name, pattern):
        match = re.fullmatch(r"!\{" + pattern + r"\}", nodes.get(name, ""))
        require(match, "missing or unsupported metadata")
        return match.groups()

    model, = read("!dx.shaderModel", r"(!\d+)")
    read(model, r'!"ms", i32 6, i32 6')
    entry, = read("!dx.entryPoints", r"(!\d+)")
    props, = read(entry, r'void \(\)\* @main, !"main", (?:!\d+|null), (?:!\d+|null), (!\d+)')
    state, wave = read(props, r"(?:i32 0, i64 -?\d+, )?i32 9, (!\d+)(?:, i32 11, (!\d+))?")
    if wave:
        read(wave, r"i32 (?:32|64)")
    dims, v, p = read(state, r"(!\d+), i32 (\d+), i32 (\d+), i32 2, i32 0")
    n, = read(dims, r"i32 (\d+), i32 1, i32 1")
    require([s for s in lines if "NumThreads=" in s] == [f"; NumThreads=({n},1,1)"],
            "missing or conflicting thread dimensions")
    n, v, p = int(n), int(v), int(p)
    require(1 <= n <= 128 and 1 <= v <= 256 and 1 <= p <= 256, "unsupported dimensions")

    code = [s.split(";", 1)[0].strip() for s in lines]
    require([s for s in code if s.startswith("define ")] == ["define void @main() {"]
            and code.count("}") == 1, "unsupported function layout")
    body = code[code.index("define void @main() {")+1:code.index("}")]
    require("ret void" in body, "missing return")
    declarations = [s for s in code if s.startswith("declare void @dx.op.setMeshOutputCounts")]
    require(len(declarations) == 1 and re.fullmatch(
        r"declare void @dx\.op\.setMeshOutputCounts\(i32, i32, i32\)(?: #\d+)?", declarations[0]),
        "missing or malformed output-count declaration")
    calls = [s for s in code if "@dx.op.setMeshOutputCounts" in s and not s.startswith("declare ")]
    require(len(calls) == 1 and calls[0] in body, "expected one output-count call in main")
    call = re.fullmatch(r"call void @dx\.op\.setMeshOutputCounts\(i32 168, i32 (%?\d+), i32 (%?\d+)\)", calls[0])
    require(call, "unrecognized output-count operands")
    a, b = call.groups()
    require(a.startswith("%") == b.startswith("%"), "mixed fixed and dynamic operands")
    dynamic = a.startswith("%")
    if dynamic:
        for arg in (a, b):
            require(sum(s.startswith(arg+" = ") for s in body[:body.index(calls[0])]) == 1,
                    "missing or ambiguous operand")
    else:
        require((int(a), int(b)) == (v, p), "unexpected fixed counts")
    return dict(threads=n, max_vertices=v, max_primitives=p, counts="dynamic" if dynamic else "fixed",
                wide=p > n, wide_dynamic=dynamic and p > n)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("listings", type=Path, nargs="+")
    rows = []
    for index, path in enumerate(parser.parse_args().listings, 1):
        try:
            raw = path.read_bytes()
            encoding = "utf-16" if raw.startswith((b"\xff\xfe", b"\xfe\xff")) else "utf-8-sig"
            rows.append(dict(index=index, sha256=hashlib.sha256(raw).hexdigest(),
                             **inspect(raw.decode(encoding))))
        except (OSError, ValueError):
            rows.append(dict(index=index, counts="unknown"))
    unknown = sum(r["counts"] == "unknown" for r in rows)
    risks = sum(r.get("wide_dynamic", False) for r in rows)
    print(json.dumps(dict(scope="static width only, slot coverage unverified", listings=rows,
                          fixed=sum(r["counts"] == "fixed" for r in rows),
                          dynamic=sum(r["counts"] == "dynamic" for r in rows),
                          wide_dynamic=risks, unknown=unknown), indent=2))
    return 2 if unknown else int(risks > 0)


if __name__ == "__main__":
    raise SystemExit(main())
