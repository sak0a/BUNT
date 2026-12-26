"""Report unused whole TEXCOORD rows for a known, validated native mesh/pixel pair."""
import argparse
import hashlib
import json
import re
import struct
from pathlib import Path
from typing import NamedTuple

MAX_FILE = 32 * 1024 * 1024
MS, PS = 13, 0
PARTS = {b"SFI0", b"ISG1", b"OSG1", b"PSG1", b"PSV0", b"STAT", b"HASH",
         b"DXIL", b"RTS0", b"ILDN", b"ILDB"}


class Refusal(ValueError):
    pass


def require(condition, reason):
    if not condition:
        raise Refusal(reason)


def parts(data, stage):
    """DXBC layout in crates/jaxe-shader/src/dxbc.rs. Accept contiguous parts only."""
    require(32 <= len(data) <= MAX_FILE and data[:4] == b"DXBC", "bad DXBC header")
    version, total, count = struct.unpack_from("<3I", data, 20)
    require(version == 1 and total == len(data) and 1 <= count <= 256, "bad DXBC size/version")
    out = {}
    end = 32 + 4 * count
    for offset, in struct.iter_unpack("<I", data[32:end]):
        require(offset == end, "overlap or gap in part table")
        tag, size = struct.unpack_from("<4sI", data, offset)
        end = offset + 8 + size
        require(tag in PARTS and tag not in out and end <= total, "bad, duplicate or unknown part")
        out[tag] = data[offset + 8:end]
    require(end == total and {b"DXIL", b"PSV0", b"ISG1", b"OSG1"} <= out.keys(),
            "missing part or trailing data")
    program = out[b"DXIL"]
    model, kind, words, tag, version, offset, size = struct.unpack_from("<HHI4sIII", program)
    require(kind == stage and (0x65 if stage == MS else 0x60) <= model <= 0x69,
            "expected mesh shader" if stage == MS else "expected pixel shader")
    require(tag == b"DXIL" and version == 0x100 + (model & 15) and offset == 16
            and words * 4 == len(program) == 24 + size and program[24:28] == b"BC\xc0\xde",
            "bad DXIL program header")
    return out


class Element(NamedTuple):
    name: str
    index: int
    system: int
    component: int
    row: int
    mask: int


def semantic(data, at, start):
    require(start <= at < len(data), "semantic offset")
    end = data.find(b"\0", at, at + 129)
    require(end > at and re.fullmatch(rb"[A-Za-z_][A-Za-z_0-9]*", data[at:end]),
            "invalid semantic name")
    return data[at:end].decode("ascii").upper()


def signature(data, producer=False):
    count, start = struct.unpack_from("<II", data)
    end = start + 32 * count
    require(start == 8 and count <= 128 and end <= len(data), "bad signature table")
    result = {}
    occupied = {}
    for i in range(count):
        stream, at, index, system, component, row, mask, rw, pad, precision = struct.unpack_from(
            "<6IBBHI", data, start + i * 32)
        name = semantic(data, at, end)
        require(stream == precision == pad == 0 and component in (1, 2, 3),
                "unsupported stream, precision or component")
        # Never use a read mask to prove a pixel input dead. Only handle mesh
        # signatures whose declared components are all written.
        if producer:
            require(not (rw & mask), "unwritten mesh output components")
        require(row < 32 and rw <= 15 and mask in (1, 2, 4, 8, 3, 6, 12, 7, 14, 15),
                "unsupported register or mask")
        require((name, index) not in result and not (occupied.get(row, 0) & mask),
                "duplicate semantic or overlapping components")
        occupied[row] = occupied.get(row, 0) | mask
        result[name, index] = Element(name, index, system, component, row, mask)
    return result


def validation(data, stage, inputs, outputs):
    """Cross-check both signatures against PSV0. Layout follows emit/container.rs::psv."""
    size, = struct.unpack_from("<I", data)
    require(size in (48, 52, 56, 60) and len(data) >= 4 + size, "unsupported PSV0 layout")
    info = data[4:4 + size]
    require(info[24] == stage and not info[25] and not any(info[33:36]), "PSV stage/view/stream")
    require(info[28:31] == bytes((len(inputs), len(outputs), 0)), "PSV element counts")
    vectors = [max((e.row + 1 for e in sig.values()), default=0) for sig in (inputs, outputs)]
    require(info[31:33] == bytes(vectors), "PSV vector counts")
    vertices, primitives = struct.unpack_from("<HH", info, 12)
    if stage == MS:
        require(info[26:28] == b"\0\x02" and 1 <= vertices <= 256 and 1 <= primitives <= 256,
                "expected triangle mesh without primitive attributes")
        x, y, z = struct.unpack_from("<3I", info, 36)
        require(1 <= x * y * z <= 128, "mesh thread count")
    else:
        require(not info[0], "pixel depth output")
    cursor = 4 + size

    def word():
        nonlocal cursor
        value, = struct.unpack_from("<I", data, cursor)
        cursor += 4
        return value

    bindings = word()
    if bindings:
        require(word() == 24, "unsupported resource record")
        cursor += 24 * bindings
    length = word()
    strings = data[cursor:cursor + length]
    cursor += length
    indices = word()
    index_start = cursor
    cursor += 4 * indices
    require(word() == 16, "unsupported PSV signature layout")
    for sig in (inputs, outputs):
        remaining = set(sig.values())
        for _ in sig:
            name_at, index_at, rows, row, packed, kind, comp, interp, flags, reserved = (
                struct.unpack_from("<II8B", data, cursor))
            cursor += 16
            require(rows == 1 and index_at < indices and packed & 0xc0 == 0x40
                    and not flags and not reserved and interp <= 7,
                    "array, dynamic, unallocated or unknown PSV element")
            index, = struct.unpack_from("<I", data, index_start + 4 * index_at)
            cols, col = packed & 15, (packed >> 4) & 3
            require(1 <= cols <= 4 - col, "PSV component count")
            if kind == 0:
                name, system = semantic(strings, name_at, 1), 0
                require(not name.startswith("SV_"), "reserved user semantic")
            else:
                require(kind in (3, 16) and name_at == 0, "unsupported system semantic")
                name, system = ("SV_POSITION", 1) if kind == 3 else ("SV_TARGET", 64)
            element = Element(name, index, system, comp, row, ((1 << cols) - 1) << col)
            require(element in remaining, "PSV and signature disagree")
            remaining.remove(element)
    expected = vectors[0] * 4 * ((vectors[1] * 4 + 31) // 32) * 4
    require(cursor + expected == len(data), "PSV dependency size")
    return vertices


def decode(data, stage):
    chunks = parts(data, stage)
    inputs = signature(chunks[b"ISG1"])
    outputs = signature(chunks[b"OSG1"], producer=stage == MS)
    if b"PSG1" in chunks:
        require(stage == MS and not signature(chunks[b"PSG1"]), "primitive or patch signature")
    if stage == MS:
        require(not inputs, "mesh input signature")
    else:
        require(all(e.system == 64 and e.index == e.row < 8 for e in outputs.values()),
                "unsupported pixel output")
    vertices = validation(chunks[b"PSV0"], stage, inputs, outputs)
    varying = outputs if stage == MS else inputs
    for e in varying.values():
        require(e.system == 0 or (e.system == 1 and e.index == 0 and e.component == 3
                                  and e.mask == 15), "unsupported rasterizer semantic")
    return varying, vertices


def refused(reason):
    return dict(status="refused", reason=reason, candidates=[], candidate_count=0,
                candidate_components=0, declared_bytes_upper_bound=0)


def scan_pair(mesh_bytes, pixel_bytes):
    """Return a JSON-compatible report. Failure is distinct from a valid empty result."""
    try:
        outputs, vertices = decode(mesh_bytes, MS)
        inputs, _ = decode(pixel_bytes, PS)
        require(("SV_POSITION", 0) in outputs, "missing mesh SV_Position")
        for key, element in inputs.items():
            require(outputs.get(key) == element, "unlinked or mismatched pixel input")
        aligned = ((vertices + 31) // 32) * 32
        declared = sum(bin(e.mask).count("1") for e in outputs.values()) * 4 * aligned
        require(declared <= 32768, "mesh output limit exceeded")
        # Nonoverlap was proved in signature(). A four-component row has no co-tenant.
        candidates = [dict(semantic=e.name, index=e.index, row=e.row)
                      for key, e in outputs.items() if e.name == "TEXCOORD" and e.system == 0
                      and e.mask == 15 and key not in inputs]
        return dict(status="ok", mesh_sha256=hashlib.sha256(mesh_bytes).hexdigest(),
                    pixel_sha256=hashlib.sha256(pixel_bytes).hexdigest(),
                    max_vertices=vertices, declared_vertex_bytes=declared,
                    candidates=candidates, candidate_count=len(candidates),
                    candidate_components=4 * len(candidates),
                    declared_bytes_upper_bound=16 * aligned * len(candidates))
    except Refusal as exc:
        return refused(str(exc))
    except struct.error:
        return refused("truncated metadata")


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("mesh", type=Path)
    cli.add_argument("pixel", type=Path)
    args = cli.parse_args()
    try:
        def read(path):
            with path.open("rb") as source:
                return source.read(MAX_FILE + 1)
        result = scan_pair(read(args.mesh), read(args.pixel))
    except OSError:
        result = refused("cannot read shader file")
    print(json.dumps(result, sort_keys=True))
    return 0 if result["status"] == "ok" else 2


if __name__ == "__main__":
    raise SystemExit(main())
