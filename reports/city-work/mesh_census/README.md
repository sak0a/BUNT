# Offline census of mesh first-lane reads

Run in a separate diagnostic window with Python 3.10+ and a trusted local DXC. Use an existing single-arm translation set. Keep game files, shader listings and caches private. The program opens only the supplied files and writes aggregate JSON to stdout. It never submits shader work.

```powershell
python -B mesh_windows.py --dxc dxc "$MeshFolder"
```

For DXIL binaries with a different suffix, add `--glob "*.ms.bin"`. For existing DXC text listings omit `--dxc dxc`. The default recursive glob is then `*.ll`. Supply UTF-8 or BOM-marked UTF-16. Individual files and multiple directories are accepted. Paths are deduplicated after resolution, byte-identical copies at distinct paths count separately. A malformed file or missing path, an unreadable listing, or a selection with no meshes gives a nonzero exit. Never use a partial result as a denominator. The scanner expects standard single-entry DXC dumps of validated BUNT shaders. It does not validate DXIL.

## Reading the result

Check the matched private cohort first. The prior baseline G had 32 meshes, 30 with first-lane reads, 49 static calls in total and 14 hypothesized group-based sites. Compare these with `mesh`, `mesh_with_waves`, `broadcasts` and `group_address`. A mismatch needs inspection of the translation revision, selection, optimizer flags or unrecognized operand spelling. No previous results are hardwired as discoveries.

Profiles group syntactically matching sites across all selected meshes.

- `group_address` requires a direct i32 broadcast of bitcast component zero of a typed float SRV load, resource properties (10,1033), nonsampler heap with both flags false, a low-ten-bit slot (optionally clamped with a literal unsigned minimum of at least 1023), and the same literal b0 row and channel feeding the element origin. It checks `((word >> 6) & 2097136) + (GroupID.x & 33554431)`. It does not infer uniformity from a descriptor flag.
- `guarded_chain` additionally requires the load and broadcast in the same block, a direct predecessor branched on a masked b0 word compared to a constant, and a single low-16 extraction followed by a path through an optional PHI, left shift by four, addition of twelve, and a raw address. The final path can include additions and unsigned minimum. This describes one use, not all consumers. `immediate_guard` does not characterize outer control flow, lane activity or branch frequency.
- `cbuffer` identifies the DXIL b0 register row and zero-based xyzw channel. A select or PHI directly before the slot mask is marked ambiguous. Unrecognized or missing sources remain unknown. `row_unobserved_dwords` and `row_unobserved_channels` only count whole components within the declared byte range of that row without an observed extract. Any unclassified constant-buffer load, nonliteral row, unsupported binding, inconsistent size or opaque aggregate use suppresses the estimate. A count of two cannot establish two slots of spare root space. Other stages, spill relocation, indirect updates, draw overrides, runtime layout and cache keys still apply. The actual host reservation is unknown in every case.
- Profiles describe static shapes, including patterns that the native optimizer may decline. No guest width, format, occupancy, backing lifetime, throughput, timing or draw count is inferred.

## Reproduce

Run `python -B test_mesh_windows.py` from this folder. Six tests include altered group IDs, slot clamps, handles, indices, PHIs, masked guards, unknown CB usage, low-16 consumers, malformed input, privacy and both text encodings.

With the [narrow typed experiment](../uniform/NOTES.md) replayed into `$NARROW`, run the program separately on `$NARROW/a` and `$NARROW/b` using `--dxc dxc`. Across 192 synthetic meshes in each arm, broadcast counts were 272 and 266, group address matches were 32 and 26, guarded chains were eight and six, and no files failed. In the 12 fixed 16712191 Wave64 fixtures, the baseline reported 11 broadcasts, four matching addresses and one guarded chain with b0[0].y and unobserved zw. The fourth address hit is a guard-sensitive control, which shows why address matches alone cannot determine eligibility. DXC binary and text scans produced identical JSON on that subset. No live city population is measured by these fixtures.
