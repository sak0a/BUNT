"""Read a private, immutable VICPSOS1 snapshot. Emit only aggregate exclusions."""
import argparse
from collections import Counter
import io
import json
from pathlib import Path
import struct

PAIRS = {
    (0x8f690b0f5dbbce02, 0x271a87c54ac648a5): "TREES",
    (0x9bfc2a16c35cb95b, 0x6590393ed93ff071): "WATER",
    (0x9bfc2a16c35cb95b, 0x8a5351822b1a4929): "WATER_mesh_alternate_pixel",
}
# pipeline::subobject includes a four-byte type. Record::subobject omits it
# but preserves trailing stream padding. Input layouts are serialized separately.
LENGTHS = {8: 332, 9: 4, 10: 44, 11: 52, 13: 4, 14: 4, 15: 36, 16: 4, 17: 12, 21: 60}
# pipeline::host::integer_format (DXGI_FORMAT)
INTEGER = {3, 4, 7, 8, 12, 14, 17, 18, 25, 30, 32, 36, 38, 42, 43, 50, 52, 57, 59, 62, 64}


def require(test, reason):
    if not test:
        raise ValueError(reason)


def take(f, n):
    data = f.read(n)
    require(len(data) == n, "truncated input")
    return data


def word(data, offset=0):
    return struct.unpack_from("<I", data, offset)[0]


def layout(data):
    f = io.BytesIO(data)
    count = word(take(f, 4))
    require(count <= 32, "oversized input layout")
    for _ in range(count):
        size = word(take(f, 4))
        require(size <= len(data) and b"\0" not in take(f, size), "bad semantic")
        take(f, 24)
    require(not f.read(1), "trailing layout bytes")


def decode(body):
    f = io.BytesIO(body)
    stages = {}
    count = take(f, 1)[0]
    require(1 <= count <= 8, "bad stage count")
    for _ in range(count):
        stage, key = struct.unpack("<BQ", take(f, 9))
        require(stage < 8 and stage not in stages, "unknown or duplicate stage")
        stages[stage] = key
    stream = take(f, 1)[0]
    require(stream in (0, 1), "bad stream flag")
    if not stream:
        require(not f.read(1), "unexpected non-stream state")
        return stages, None
    parts = {}
    while f.tell() < len(body):
        kind, size = struct.unpack("<II", take(f, 8))
        require(kind not in parts and size <= len(body), "bad subobject header")
        require(kind == 12 or LENGTHS.get(kind) == size, "unsupported type or size")
        parts[kind] = take(f, size)
        if kind == 12:
            layout(parts[kind])
    require(not (11 in parts and 21 in parts), "conflicting depth descriptions")
    if 15 in parts:
        require(word(parts[15], 32) <= 8, "bad target count")
    return stages, parts


def screen(stages, state):
    reject, unknown = set(), set()
    if state is None:
        return reject, {"no_stream"}
    if set(stages) != {1, 7}:
        unknown.add("extra_stages")
    depth = state.get(11, state.get(21))
    if depth is None:
        unknown.add("depth_omitted")
    else:
        enabled, write, op, stencil = struct.unpack_from("<4I", depth)
        if not enabled:
            reject.add("depth_disabled")
        if write != 1:
            reject.add("depth_not_written")
        if op not in (2, 4, 5, 7):  # LESS, LESS_EQUAL, GREATER, GREATER_EQUAL
            reject.add("depth_comparison")
        if stencil:
            reject.add("stencil")
        if 21 in state and word(depth, 52):
            reject.add("depth_bounds_requested")
    if 16 not in state or word(state[16]) not in (20, 40, 45, 55, 118):
        unknown.add("depth_format")
    if 17 not in state:
        unknown.add("samples_omitted")
    elif struct.unpack_from("<II", state[17]) != (1, 0):
        reject.add("sample_count_or_quality")
    if 9 in state and word(state[9]) != 0xffffffff:
        unknown.add("sample_mask_or_quad")
    if 10 in state:
        raster = state[10]
        if word(raster, 36):
            reject.add("forced_sample_count")
        if word(raster, 40) or any(raster[12:24]):
            unknown.add("conservative_or_bias")
    if 15 not in state:
        unknown.add("targets_omitted")
        formats = ()
    else:
        targets = struct.unpack("<9I", state[15])
        formats = targets[:targets[8]]
        if not formats:
            reject.add("no_color_target")
        if not all(formats):
            unknown.add("unknown_target_format")
    if 8 not in state:
        unknown.add("blend_omitted")
    else:
        blend = state[8]
        if word(blend):
            reject.add("alpha_to_coverage")
        for i, fmt in enumerate(formats):
            offset = 8 + (i if word(blend, 4) else 0) * 40
            if word(blend, offset):
                if fmt in INTEGER:
                    unknown.add("integer_blend_overridden")
                else:
                    reject.add("blend_requested")
            if word(blend, offset + 4):
                reject.add("logic_op")
            if blend[offset + 36] != 15:
                reject.add("incomplete_write_mask")
    return reject, unknown


def inspect(f):
    require(take(f, 8) == b"VICPSOS1", "wrong file tag")
    groups = {name: dict(records=0, rejected=0, unknown=0,
                         rejection_reasons=Counter(), uncertainties=Counter())
              for name in PAIRS.values()}
    total, used = 0, 8
    while prefix := f.read(4):
        require(len(prefix) == 4, "truncated record length")
        size = word(prefix)
        total += 1
        used += 4 + size
        require(total <= 1_000_000 and size <= 1 << 20 and used <= 1 << 30, "input limit")
        stages, state = decode(take(f, size))
        label = PAIRS.get((stages.get(7), stages.get(1)))
        if label:
            group = groups[label]
            reject, unknown = screen(stages, state)
            group["records"] += 1
            group["rejected" if reject else "unknown"] += 1
            group["rejection_reasons"].update(reject)
            if not reject and not unknown:
                unknown.add("draw_state_unverified")
            group["uncertainties"].update(unknown)
    require(total, "no records")
    return {"scope": "saved recipes only, no eligibility or draw frequency",
            "total_records": total, "pairs": groups}


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("snapshot", type=Path)
    args = cli.parse_args()
    try:
        with args.snapshot.open("rb") as snapshot:
            result = inspect(snapshot)
    except OSError:
        cli.error("cannot read snapshot")
    except ValueError as exc:
        cli.error(str(exc))
    print(json.dumps(result, indent=2, sort_keys=True))
