# CPU address predecode from the submitted root word

This is an isolated source experiment on #66 at `64b4941d913584ec617fcde1d2009a884c8c5450`. Apply `shader.patch` and [host.patch](../mesh_host/host.patch) together in a fresh checkout. The GPU Cargo feature `city-root-predecode` enables both. The pixel experiment is separate and touches the same files. No runtime files in the report branch have changed.

## What the proof needs

The earlier [predecode experiment](../../city-work/predecode/README.md) added a test parameter. BUNT cannot rely on its value. This pass requires the existing native root signature, with the original source at b0 word 1 and a live table at word 4. Their two rows already consume eight dwords. The exact guest layout leaves 6 and 7 unused. The derived fields have distinct internal tags and never appear as title parameters. No new root dwords, descriptor or memory round trips are needed.

1. Refuse non-native, spilled, emulated, probe, exact-count, non-Wave64, alternate-layout, UAV-writing and nonmatching thread or topology cases. Require the modern optimizer, folding and dead code elimination. An unset optimizer environment is a control. Do not silently force a pass on.
2. Follow the actual first-lane consumer back to component 0 of a typed SRV. Check the heap flags, group expression, binding identity and **same SSA word** behind `word & 1023` and `(word >> 6) & 0x1ffff0`. Require a single match. The existing immutable row 1 load in the entry block can move immediately after row 0. No heap read moves. Keep both the branch and first-lane operation, all indexing and every other use.
3. Replace only the proved arithmetic with row 1 columns 2 and 3. Add both tags on success. Use a separate source key, versioned cache entries and [packet rules](../mesh_host/README.md). Compute both fields from the actual submitted value immediately before root deduplication. Retain the old shader path on refusal. The full VMP1 tag validation, compiled feature pairing and replacement path belong to this experiment.
4. Adding the patch changes the scratch build's shader source fingerprint even when disabled. Use private caches on both arms. Never compare a cold miss on one arm with a warm hit on the other.

## Checks

From a clean checkout containing this report on Linux, use Python 3.10+, Git, cc, Rust 1.98.1 with the Windows MSVC standard library and cached dependencies, DXC/DXV 1.10.2611.19. Use a fresh path without spaces outside the repository. The test guest and link shims are derived from #66 and #64 in scratch only.

```sh
out=$(mktemp -d)
kit="$PWD/reports/city-bindings"
python3 -B "$kit/mesh/check.py" "$PWD" "$out/mesh"
cmp "$kit/mesh/results.csv" "$out/mesh/results.csv"
python3 -B "$kit/mesh/adjacent_profiles.py" "$PWD" "$kit/mesh" "$out/adjacent"
python3 -B "$kit/mesh_host/replay.py" "$PWD" "$out/bind" "$out/adjacent"/{amd,rdna2,low}-{off,on}
bash "$kit/mesh/cross.sh" "$PWD" "$out/cross"
```

- Main matrix, 8 shapes × 2 guest widths × 8 profiles × 3 arms. All 384 passed DXV. Four enabled outputs changed, representing two synthetic programs on two profiles. All other metadata and DXIL matched the corresponding unmodified reference. Unconfigured fixed shapes went from 76 to 75 and 70 to 68 body operations. With AMD flags and limits 999999 / 606782 the counts were 77 to 76 and 71 to 69. The [event comparison](../../city-work/predecode/verify.py) substitutes only known equivalent expressions and compares branch labels, joins, calls and observable writes. This assumes the host fields agree.
- The [host replay](../mesh_host/README.md) consumes all 384 emitted shader and metadata pairs. It also checks the old zero-value failure, all 2²⁷ field combinations and 65,536 changed and repeated root packets, plus cache refusal, stale state, replacement and signature reset. It uses extracted production functions with a recording command list. It does not submit a draw.
- Independent expanded run, 256 paired comparisons including 64 threads, additional root layouts, probe, narrow heap and RDNA2. Two changes each on AMD and RDNA2. No changes with a 511 title limit or disabled dead code elimination. **Existing diagnostic failure** in the latter profile only. Four synthetic probe cases have an unused atomic intrinsic on both sides and fail DXV. The fixture accepts only that specific error on unchanged probes. No such output is an eligible candidate.
- Independent reproduction found that an earlier guard ran cleanup with `DEAD` disabled. The corrected guard requires that bit. Both enabled and disabled shader library suites passed 185 with eight skipped. Windows-target Rust checking exercises the actual GPU crate with native C++/SEH steps skipped and BLAKE3 pure Rust. It gives no Windows build or driver verdict.
- [Private census](census/README.md) is the next coverage gate. Supply only trusted, local, matched guest and translated pairs. A synthetic public-entry-point run admitted two of four, and a corrupted control produced no score. The earlier 14 first-lane sites cannot be converted to an eligible draw count from this test.
