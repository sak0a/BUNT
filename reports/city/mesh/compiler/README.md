# Same-lane mesh indices on RADV null

Compile only. Synthetic 128-lane mesh with varying group and lane indices in
[0,127], fixed vertex stores and one primitive per lane. Each baseline
clears the lane's own index triple before exporting. Each merged version
stores once, retaining the zero triple for lanes without an export. The
plain case always overwrites. Masked skips one in four lanes. Phi uses
the same mask and a branch hint on both sides to preserve the join in
the merged SPIR-V. The unhinted merged shader becomes a select.

## Result

DXC retained both baseline index stores for all three pairs. The script
checks the SPIR-V primitive built-in, lane pointer, zero initialization,
store counts, final operation and conditional branches. RADV emits one
static primitive export in all 18 linked pipelines. Plain and phi mesh
machine bytes match within each target. Masked has different register
assignments and scheduling, with three conditional masks per side and
no change in instruction count or code size. Pixel bytes match for each
pair. The table in summary.txt gives baseline/merged. stats.json includes
full stage digests over machine words checked against reported byte counts.

This rejects a simple assumption that fewer shader output writes necessarily
save backend work. These HLSL fixtures exercise Vulkan and a null compiler.
They do not measure execution, establish native DXIL driver behavior, or
test production shader eligibility. Group ID supplies dynamic synthetic data
and does not model the DXIL transform's call whitelist.

## Reproduce

Use Linux with Python 3, g++, Vulkan headers and loader, DXC 1.10.2611.19,
SPIR-V Tools 2025.1 and Mesa RADV 25.0.7 with null targets and disassembly.
Use the [linked material test at 02edc55](https://github.com/sak0a/BUNT/tree/02edc55f7b4288223b85c4ab58ae2ffcfa7991c3/reports/frontier/pairs)
in a separate worktree to obtain the harness and color stage. Set MESH_OUT to its scratch output directory. From this checkout's root use

```sh
out="$(mktemp -d)"
cp "$MESH_OUT/raster" "$MESH_OUT/color.spv" reports/city/mesh/compiler/{mesh.hlsl,compare.py} "$out/"
python3 -B "$out/compare.py" /usr/share/vulkan/icd.d/radeon_icd.json > "$out/summary.txt"
```

The comparison adapts [the packed guard experiment](https://github.com/sak0a/BUNT/tree/7a10c955b1a3a17fc5a39c17cae9b2e0a0d71ae0/reports/frontier/corners/compiler).
Only the compile-only mode runs. Inspect stats.json and the disassembly diffs for both variants on each backend before interpreting new compiler versions.
