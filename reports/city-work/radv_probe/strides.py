"""Follow-up to probe.py. Specialize 32-bit-channel stride, preserve the broadcast."""
from pathlib import Path
import sys
import json

from probe import assemble, check, driver, spv, storage


def main(icd):
    stats = json.loads(Path("stats.json").read_text())
    text = storage(spv("ssbo-branch-a"))
    match = "%idx = OpShiftLeftLogical %uint "
    check(text.count(match) == 1, match)
    element = text.split(match)[1].split()[0]
    op = match + element + " %uint_2"
    print("stride family wave instructions bytes reads formatted scalar_buffer vector_buffer vgpr sgpr pixel_equal digest")
    for step in (4, 8, 12, 16):
        repl = {
            4: "%idx = OpCopyObject %uint " + element,
            8: "%idx = OpShiftLeftLogical %uint " + element + " %uint_1",
            12: "%idx = OpIMul %uint " + element + " %uint_3",
            16: op
        }[step]
        name = f"stride{step}"
        ir = assemble(name, text.replace(op, repl))
        check(ir.count("OpGroupNonUniformBroadcastFirst") == 3, "missing broadcast")
        for family in ("navi21", "navi31", "gfx1201"):
            for wave in (64, 32):
                base = f"{family}-{wave}-ssbo-branch-"
                ref = stats[base + "a"]
                m, _ = driver(icd, name, family, wave, "ssbo")
                if step == 16:
                    check(m["sha256"] == stats[base+"retain"]["sha256"], "reference")
                check(m["pixel"] == ref["pixel"], "pixel control")
                check(m["first"] + 1 == ref["first"] and m["scalar_buf"] == ref["scalar_buf"] + 1
                      and m["format_x"] == 0 and m["vector_buf"] == 0, "scalarization")
                print(step, family, wave, *(f"{ref[k]}/{m[k]}" for k in (
                    "Instructions","Code size","first","format_x","scalar_buf","vector_buf","VGPRs","SGPRs")),
                    1, m["sha256"])


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve(strict=True))
