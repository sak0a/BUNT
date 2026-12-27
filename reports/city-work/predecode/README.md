# CPU decoding of the typed mesh lookup

**Hold for binding evidence.** The strongest synthetic result is the late substitution of both fields in a row the shader already reads. Every tested compiler configuration got shorter by 1–4 AMD instructions, including both tested wave widths on GFX1201. This falls short of the plan's strict threshold of at least two instructions in *every* configuration. No real shader has been shown to have the extra root capacity or a legal side channel to populate it. No Windows timing or CPU overhead was measured.

## Why insertion order matters

This follows the [typed lookup](../uniform/NOTES.md) and [host-side feasibility study](../format_path/README.md). The source is the same synthetic packed root word as in the earlier guarded GFX10 mesh fixture. The inferred heap slot is `word & 1023`. The element origin is `(word >> 6) & 0x1ffff0`. Group ID supplies the varying part. The original guest branch, typed SRV, first-lane broadcast, low 16-bit extraction, join and dependent 16-byte-stride raw read stay in place.

The synthetic root layout explicitly adds slot 3 with two dwords at indices 6/7 or 8/9 of b0. The first pair shares a row with an existing user-table word. The second requires an extra row. Neither allocation is inferred from unused bytes. The harness verifies ordered user metadata for each extra dword. The CPU model creates a private snapshot with two appended words and leaves its input untouched. Its declaration is a test contract. No production host code or guest program is patched.

- Early substitution in `predecode.rs` happens before BUNT cleanup. Correct root data still loses the optimizer's proof of high bits. A slot round trip via byte addressing retains an extra mask, and an element upper bound becomes an explicit UMin. All guarded both-field cases combined improve in four, tie in six and regress in 14 of 24 configurations.
- Late substitution in `late.rs` first lets normal optimizations prove their original bounds. Only then can it replace the two exact integer expressions derived from the tracked b0 source. The same source read, mask constants, six-bit shift and direct root layout are required. The shader never issues an unchecked new load. The only possible added input is the explicitly declared cbuffer row. The original source word remains for the branch. This proof assumes the CPU always supplied both exact fields from the same **final** immutable packet.

## Compiler evidence

Same #64 source commit `0e05f5872ae26daaf54e76509b9ea7339f777eec`, guest Wave64, fixed counts, 128 threads, optimizer mask 16712191, scalar BFE width four. Guest code is identical within each configuration. `0-control` omits extra root metadata. `6-control` and `8-control` use the respective candidate declarations and preallocated words with the unmodified arithmetic. Their machine code matched `0-control` in all 48 comparisons. This separates mandatory input setup from arithmetic changes but cannot measure host binding work.

| Shape and two-field arm | DXIL | AMD static count delta | Shorter / equal / longer | Extra scalar buffer instructions |
|---|---:|---:|---:|---:|
| Guarded, early 6/7 | 76 → 77 | −1 to +1 | 2 / 6 / 4 | 0 |
| Guarded, late 6/7 | 76 → 75 | −4 to −1 | 12 / 0 / 0 | 0 |
| Guarded, late 8/9 | 76 → 76 | −4 to −1 | 12 / 0 / 0 | 1 |
| Unguarded, late 6/7 | 70 → 68 | −4 to −1 | 12 / 0 / 0 | 0 |
| Unguarded, late 8/9 | 70 → 69 | −4 to +1 | 6 / 1 / 5 | 1 |

The guarded late 6/7 shader takes 132 → 129 instructions for GFX1201 Wave64 and 124 → 121 for Wave32 in the storage-buffer mapping. The texel mapping gives 142 → 138 and 135 → 131. The mapping changes raw downstream reads. The source typed load remains typed in both. All 360 linked null pipelines used the [companion RADV harness](../radv_probe/README.md), two raw binding choices, Navi21/Navi31/GFX1201 and two EXEC widths. All pixel digests matched their controls. No both-field case altered first-lane counts, VGPRs, SGPRs, scratch or LDS allocation. The driver may fetch a larger scalar payload within an unchanged number of instructions. No memory bandwidth or throughput conclusion follows.

- `verify.py` validates all 480 containers with DXV. Among 96 controls and 384 candidate outputs, 24 changed and 360 retained identical bytes relative to the corresponding declared-layout control. Exact counts, guest Wave32, changed shift, wrong source, wrong masks, one-word layout and non-heap input are negative cases.
- The verifier compares all labeled branch edges, phis, non-cbuffer calls, stores and output operands for the positive fixtures using normalized SSA expression graphs. It checks the declared row and channel selections. It treats the two known redundant range operations as identities under the host contract. Nine altered DXC listings were detected, including guard, selector, format, broadcast operand, join and dependent-address mutations. The unextended positive DXIL files also matched the earlier uniform experiment byte for byte.
- `host.rs` checks 4,194,304 addresses, including group wrap, all 1024 selector values and all 131072 element origins, plus 14 invalid layouts. It is an eligibility and arithmetic model. Its vector allocation is no recommendation for production.

## Reproduce

Use the #64 Linux harness dependencies, Rust, DXC/DXV, SPIRV-Tools, RADV and validation layers per the companion compiler kit. TOOL must contain its built probe, convert, probe.py, cb/ and control.spv. Use fresh external working directories, absolute paths and Python assertions. No GPU dispatch occurs.

```bash
set -eu
rustc -O --edition 2024 "$KIT/host.rs" -o host
./host
python3 -B "$KIT/emit.py" "$BASE" "$PWD/out"
python3 -B "$KIT/verify.py" "$PWD/out" > matrix.csv
cmp matrix.csv "$KIT/matrix.csv"
python3 -B "$KIT/negative.py" "$PWD/out"
python3 -B "$KIT/compiler.py" "$PWD/out" "$TOOL" "$ICD" > compilers.csv
python3 -B "$KIT/summarize.py" compilers.csv > summary.csv
cmp compilers.csv "$KIT/compilers.csv"
cmp summary.csv "$KIT/summary.csv"
```

Discard the scratch directory to roll back. `emit.py` edits only external copies of the translator. The injector relies on the synthetic layout and validated source, does not implement deployment gates, and must stay outside the engine. A future host variant needs formal space in the translated signature, budget and spill checks, separate cache keys, verified slot and row binding, exclusion of late or indirect writes and proof of no stale snapshot across all updates. Confirm real eligibility, record CPU cost, compare images, and use warmed city, fast and quiet matched blocks before considering adoption.
