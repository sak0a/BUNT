# Eliminate a dependent view-shift read for aligned tables

V1 and V2 require exactly two root SRVs for stride (`t255`) and shift (`t253`). The city diagnostic ruled out that assumption for most pixel variants. It did **not** report the complete alternative root histogram. This experiment targets an actual BUNT binding path, with synthetic inputs. Whether any city PS follows it is still unknown.

## First decision without launching the game

Use DXC and run `python -B reports/city-bindings/pixel_table/layout.py PRIVATE_FOLDER` separately on flat folders of final ordinary and masked pixel DXIL files. Use the existing trusted corpus and check both denominators. Keep all filenames, binaries and logs private. The result counts files declaring individual raw SRVs at 252, 253 or 255 in space 1. `+other` indicates additional singleton SRVs in that space. Names and guest identifiers are never printed. This is a declaration screen only. Dead declarations can survive. Ranges, different register spaces and missing inputs need separate review.

If no group contains **both 252 and 253**, stop this experiment for that corpus. No drive is needed. A positive result still requires guest translation, the effective PS and a verified descriptor lifetime at each bind.

## Why this differs from pairing metadata

In BUNT's `lower.rs`, `heap_slot` reads a table entry from `t252`. For an inline heap address, `listed_shift` uses that word's own offset. For a slot, it looks up the alignment bias via `t253`. A slot with verified zero bias can use zero directly. The new lowering keeps the inline selection, original handle, offset and wrap protection. It requires no paired SRV, larger list, CPU address calculation or GPU readback.

[The patch](table.patch) exposes a scratch-only `table_request` taking an explicit ABI. It changes only scalar table loads and refuses mixed or unresolved shift use when a shift root survives. It retains the original host resource plan even when the variant no longer needs `t253`. It never installs or selects the variant in BUNT. This is a second translation for lab comparison. The normal entry point stays on the baseline. Do not mix these files with the mesh experiment or a live cache.

[The selection model](select.rs) tests the missing host contract separately. It assumes the following facts have already been established.

- Bind the exact variant PSO, **entire root packet**, heap, **bound t252 view and chunk including its epoch**, and immutable generation together. The same list can be used with a different table base. A command-list identifier alone is insufficient.
- Supply final words from absolute dword zero after per-stage fixups. Prove an exclusive end covering every reachable index for all lanes and draws, including nonzero base offsets. All non-inline words in that prefix must resolve to known slots with published zero shift. The scan is deliberately conservative.
- Hold the backing, final table and descriptors stable through GPU completion. A relaxed CPU mirror can change before the mapped GPU word. A CPU check by itself is insufficient. No host lease, reachability analysis, private PSO installation or GPU execution is provided here. Use the original PSO whenever proof is missing.

## Replay

From the checkout use the [pixel fixture toolchain](../pixel_emit/README.md) with DXC and DXV on PATH. Use a fresh directory outside the checkout. The tests need no game files.

```sh
set -eu
out="$(mktemp -d)/pixel"
kit=reports/city-bindings/pixel_table
python3 -B "$kit/check.py" "$PWD" "$out"
python3 -B "$kit/oracle.py" "$out"
python3 -B "$kit/layout.py" "$out/amd/control"
```

All 96 synthetic DXIL containers passed DXV. Of 48 comparisons across generic, AMD and RDNA2 profiles, the 36 table variants each removed one raw load and seven static DXIL instructions. The 12 resource-heap controls stayed byte-identical. These fixtures repeat code across wave widths. They have no statistical relationship to city coverage. The offline shader suite passed 185 with 8 ignored after fixture removal.

The [independent interpreter](oracle.py) replayed the straight-line subset, treating payload addresses as observable and assuming coherent scalar wave input. All 18,432 aligned or inline cases matched. All 108 deliberately unaligned cases differed, demonstrating why the host proof matters. The selection tests reject stale packets, stale resources, incomplete ranges and nonzero biases. This does not verify physical wave behavior, D3D12 images or driver cost.

**Hold for verification.** The alignment assumption may rarely hold. Repeated list scans or PSO switches could exceed the benefit. Count eligible binds and their intervals before any trial, compare images and GPU validation separately, then require matched uninstrumented measurements. Discard the scratch tree to roll back.
