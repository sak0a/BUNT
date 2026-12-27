# Which shader edits reach AMD machine code?

Only the existing #64 stack improved all tested scalar-ordinal fixtures on this compiler path. This is a compilation experiment. It does not time the game or run the Windows driver.

## Method

The input path is a synthetic GFX10 guest → BUNT native translator → DXV → dxil-spirv → spirv-val → linked mesh and pixel stages on RADV null. No queue executes work. We check the disassembly against reported code length, hash its machine words, record branch counts, require one static primitive export, check the selected EXEC width and require identical pixel words within each comparison. `same_machine_code` compares with the first arm of each fixture and target. See the [toolchain and binding restrictions](../radv_probe/README.md). Parsing follows the [BUNT mesh compiler report](https://github.com/sak0a/BUNT/blob/861ba6e85dd75d79d2e2e3db7187e033428ad8f9/reports/city/mesh/compiler/compare.py).

For the first 324 pipelines, nine synthetic fixture kinds × two edge flag settings × three AMD targets × two physical wave modes × three BUNT revisions. Fixed counts, guest Wave64, 128 threads, scalar BFE width four, optimizer mask 16712191. `main` = 703aff49, `packed` = cd79d5d from #63, `ordinal` = 0e05f58 from #64 including #63. Two flags often generate identical code. These cases are correlated controls.

| Synthetic city case | Main | #63 | #64 |
|---|---:|---:|---:|
| Navi21 wave64 | 91 | 81 | 78 |
| Navi31 wave64 | 103 | 90 | 86 |
| GFX1201 wave64 | 110 | 96 | 92 |
| Navi21 wave32 | 86 | 76 | 73 |
| Navi31 wave32 | 93 | 80 | 76 |
| GFX1201 wave32 | 100 | 86 | 82 |

Both edge flags gave these results. Across the 108 matched configurations, #64 reduced the static mesh instruction count by 2–18 vs main. #63 alone improved 36 and tied 72. Within each set, VGPR, SGPR, scratch and LDS counts stayed equal. The fixture isolates arithmetic. A full material, Xbox game capture, D3D12 PSO and real memory traffic are outside its scope.

## Challenging the follow-up candidates

The other 216 linked pipelines used the [group](../link/README.md), [join](../rejoin/README.md) and [primitive cull](../geometry/README.md) fixtures. Here `changed` is the packed PHI follow-up against #64. It differs from `packed` in the three-revision screen above. Deltas below are candidate minus #64.

| Candidate | Configurations | Fewer / equal / more instructions | Range |
|---|---:|---:|---:|
| Grouped exports | 30 | 0 / 30 / 0 | 0 |
| Depth-only trim | 6 | 0 / 6 / 0 | 0 |
| Bypass-only zero (edge) | 18 | 0 / 18 / 0 | 0 |
| Packed PHI (changed) | 18 | 5 / 9 / 4 | −1 to +2 |
| Integer-only diamond | 18 | 8 / 2 / 8 | −3 to +3 |
| Explicit primitive cull (B) | 36 | 0 / 0 / 36 | +5 to +10 |

Grouping, trim and edge also matched every corresponding machine word. The grouping partner consumes every row. The simpler join fixtures and trim use a position-only partner. No changes were observed in allocated VGPRs, SGPRs, scratch or LDS within any pair. All arms emitted a single static primitive export, even with multiple source index writes. Native translator evidence takes precedence over the friendlier HLSL analogue in the join kit. A more expensive explicit cull could still benefit fixed-function processing, which is outside the compiler model. Keep every follow-up off until measured.

## Reproduce

Use the exact pins and clean sources. Prepare the [RADV kit](../radv_probe/README.md) in scratch, plus the [link](../link/README.md), [join](../rejoin/README.md) and [cull](../geometry/README.md) runs. Set TOOL to the directory containing the built `probe` and `convert`, LINK to the output of the link replay, JOIN to the folder containing `base`, `changed`, `edge` and `diamond`, and CULL to the folder containing `A` and `B`. Use an external working directory for generated files.

These runs used DXC 1.10.2611.19, Mesa RADV 25.0.7, SPIRV-Tools 2026.5 and Vulkan validation layers 1.4.363. SPIRV-Tools 2025.1 and the validator embedded in layer 1.4.309 falsely reject well-formed boolean cull arrays. See [the reproduction and malformed negative control](../cull_review/README.md). Upgrade both validators to reproduce this screen.

```bash
set -eu
export VK_DRIVER_FILES="$ICD" VK_ICD_FILENAMES="$ICD"
cp "$KIT"/{prepare.py,screen.py,check.sh} .
python3 -B prepare.py "$MAIN" "$PR63" "$PR64" "$PWD/stack"
bash check.sh "$TOOL" "$LINK" "$JOIN" "$CULL" "$PWD/stack"
for f in {geometry,stack}-{auto,gewave32}.csv; do cmp "$f" "$KIT/$f"; done
```

`ICD` must identify the Mesa radeon ICD. Do not mix hardware data into this comparison. The compiler program requires RADV null. New tooling or a different driver revision may change exact results. Retain the matching logs and reconsider the results on such changes.
