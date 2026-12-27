# Pixel metadata read experiments

Offline lab based on BUNT #64 at `0e05f5872ae26daaf54e76509b9ea7339f777eec`. No PC execution, real shader material, runtime flags, measured performance, hardware verdict or change to the original source. Discard these scratch builds for rollback.

## Inspect actual city pixel shaders first

The portable census uses only Python 3.10+ and the local `pixel_reads.py` from #64. In PowerShell, pass one directory of **one arm** at a time. An optional `--glob "*.ps.bin"` changes the filename pattern. Without `--dxc` it reads UTF-8 `*.ll` listings. It recursively scans matching files, deduplicates paths, ignores non-pixel stages and prints one aggregate JSON object. No shader contents or names are output.

```powershell
python -B pixel_windows.py --dxc dxc D:\private\ordinary
python -B pixel_windows.py --dxc dxc D:\private\masked
```

1. Reconcile `pixel`, `raw_sites` and unreadable/malformed/unparsed counts against an independent count before interpreting zeros. Unknown formats must be audited separately.
2. `host_overlap_pairs` counts consecutive partially overlapping literal windows on supported singleton root SRVs. If this is zero, retire that patch for the sample. `trailing_sites` counts raw reads with higher components unused by any extract. The driver or optimizer may already remove these.
3. `stride_shift_same_offset_in_block` looks for scalar t255 and t253 reads of the **identical offset SSA ID or literal** in one block. It counts disjoint opportunities, consuming each logical pair once. This is a broader screen for a new immutable metadata layout. It does not prove lifetime, host alias or execution safety. Dynamic expressions with different IDs that compute the same offset can be missed. If zero, do not implement this layout based on the sample.
4. Only pursue actual matches if they materially affect dominant draws. Recreate exact PSOs, compare dispatch-equivalent outputs and check memory, under repeated matched city, quiet and streaming runs. No launch or benchmark action occurs here.

## Overlapping raw reads

`emit/bitcode/opt.rs` already merges contiguous loads, sometimes including one-word gaps, and trims trailing components. Its first pass skips overlaps and its second looks for exact adjacency. The small lab patch handles a different pattern. A two-dword read at byte 64 followed by two dwords at byte 68 asks for three distinct words. With the same typed operation and annotated handle in a single block, one three-word load can serve all four extracts. The patch also accepts a four-word union. No load shifts right and no extra source word is fetched.

The experiment only considers literal aligned 32-bit raw SRV reads from BUNT host shifts, memory or stride tables (t253, t254, t255 in space 1). The root allocations are bounded independently at 8, 16 and 8 MiB respectively using `SLOT_STRIDES_COUNT` and `MEMORY_PAGES` in `emit/shader.rs`. The existing optimizer treats host tables as immutable for a valid draw. This remains a precondition. Do not use the patch for concurrently mutating slots. It rejects t252, heap indices, status, opaque uses, other alignments, writes, barriers and unknown calls. It removes the two source aliases that would otherwise make the source-key test fail. Separate cache directories remain necessary.

`dxil.csv` contains 40 paired real BUNT Shader-builder fixtures across 16712191, 16716287, unset and 0. These enter the translator's DXIL builder directly, without guest decoding. Three of ten in each active profile changed, **13 to 12** static statements, two reads to one. The other 34 pairs were byte-identical. All 80 containers passed DXV. A symbolic data-flow check matched the exact original (binding, byte offset) of every output component and the set of accessed words for every change. The compile-only out-of-range negative case is never executed. The baseline already merged the simple adjacent case. A separate Rust test checks 18 constructed IR cases including status, offset overflow, out-of-bounds, nonuniform heaps, UAVs, atomics and barriers. The isolated suite without fixtures passed 185 with eight ignored. Greater vector width could cost registers. Additional compiler work may outweigh a tiny change on rare shaders. Real incidence and frame-time benefit are unknown.

## Paired descriptor metadata

`emit/lower.rs` constructs independent lookups in `shift_at` and `slot_stride`. Both clamp a heap index to 2²¹−1 before reading one dword. `metadata.hlsl` screens two alternative data layouts for a slot that needs both. DXC 1.10.2611.19 PS 6.6 and DXV accepted four independent synthetic shaders.

| Mode | Record | DXIL statements | Raw calls | Bytes requested | Status |
| --- | --- | ---: | ---: | ---: | --- |
| 0 | Separate t255 stride and t253 shift | 14 | 2 | 8 | Reference |
| 1 | Packed 30-bit stride and shift tag | 20 | 1 | 4 | More arithmetic |
| 2 | Adjacent stride and shift | 11 | 1 | 8 | Most promising if frequent |
| 3 | Naive packed | 13 | 1 | 4 | Incorrect |

A separate Vulkan compute analogue ran on Mesa llvmpipe with validation. Each mode read two immutable snapshots, each with 2,097,152 slots and 64 out-of-range queries clamped to the last slot. All 4,194,432 queries per valid mode returned both expected integers. The naive version failed 262,144 queries because it lost the `SHIFT_STRUCTURE=0x80` marker. The packed host prototype reserves all-ones for this marker and rejects strides above 30 bits, unsupported shifts, and nonzero CBV shifts. There is no proof that every host view would qualify. Never truncate unsupported values. Use the original snapshot instead.

**Do not install these layouts directly.** The current code publishes stride after descriptor and shift for some AMD paths, with zero disabling unsafe reads. Existing replacement shaders and acceleration-structure guards also consume the old t253 ABI. Use separate versioned bindings, forbid reuse until the corresponding GPU fence completes, keep invalidations ordered and preserve the original snapshot on every uncertainty. A Load2 does not guarantee atomic publication. A full-size additional paired table costs 16 MiB per live snapshot, packed costs 8 MiB, plus construction and update traffic. One hardware memory operation, cache hit improvement and AMD ISA quality are all unproven. A later prototype could construct a compact per-batch table only for stable slots with sufficient observed reuse.

## Reproduce

Run from a fresh copy of the kit outside the source checkout in a path without spaces. Use Linux, Rust with locked dependencies available offline, cc, Python 3.10+, DXC and DXV on PATH. Set `BASE` to the full pinned #64 checkout including `shaders/replace`.

```bash
bash replay.sh
```

The HLSL and Vulkan study is independent. Install C++17, Vulkan headers, loader, validation, SPIRV-Tools and a Mesa CPU ICD. Ensure only the software driver is visible via `VK_DRIVER_FILES`. Run with assertions enabled.

```bash
bash metadata.sh
```

The Vulkan test writes only synthetic integer tables. The HLSL DXIL programs are disassembled, counted and validated. CPU Vulkan executes separately compiled SPIR-V, so this test does not prove Windows shader code generation.

## Existing replacement shaders

Run `python3 -B replacements.py "$BASE"` to compile the fork's existing `7c649c422f6208e4.pixel.hlsl` and the alternative vignette version in temporary directories. The script replaces only explicit leading .xy and .xyz consumptions of four-word constant and heap loads with two- and three-word loads at their original offsets. On each A/B program it fails if any entry body instruction differs except the raw-load mask, or if any changed result has a consumer outside the new mask. It never writes to the checkout or installs a replacement.

DXC 1.10.2611.19 PS 6.6 and DXV accepted all four containers. The two references offered no literal overlaps or paired stride/shift reads. Both alternatives had exactly eight mask changes and 13 fewer statically requested words. The ordinary version went from 201 to 188 words at 84 sites. The vignette variant went from 210 to 197 at 87 sites. The two versions are alternatives. Do not sum their work. Neither static count represents dynamic execution, ISA load width or actual memory traffic. These existing public source files are independent of the private city sample. No connection to the costliest draws has been established. A D3D12 driver may already prune such lanes. Require in-range backing, shader-cache isolation, validated PSOs and output equivalence before any runtime experiments. No leading component was shifted.

The columns in `replacements.log` are static dwords, sites, literal overlaps, paired stride/shift lookups, loads with unused trailing components, and unused trailing dwords.
