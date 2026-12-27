# Independent machine-code checks

I recompiled the saved synthetic SPIR-V on Mesa RADV null, using a separate disassembly parser and regenerated pixel partners. All 540 pipeline links reproduced both stage digests, code size, static instructions, branch counts, VGPRs, SGPRs, scratch and LDS. Every program had one static primitive export and the expected execution-mask register width. The three source pins were clean for the shader, Tracy, manifest, lock and guest harness inputs. The guest fixture injected into each scratch build matched the same #64 source byte for byte.

## What survives compilation

The 108 paired #64 versus main comparisons represent 60 distinct mesh machine-code pairs. All counts fell by 2–18 static instructions. Comparing #64 with #63 alone isolates an incremental 2–7 instructions. This supports testing #64 first. The same fixture family deliberately reconstructs a thread ID in every case. The results cannot establish how common that pattern is in a game or the expected frame-time delta.

A shorter shader does not guarantee improved latency. For the synthetic leader on Navi31 under the Wave32 compiler setting, main and #64 produced 77 and 73 instructions. ACO's modeled latency was 175 and 184, even as its inverse-throughput estimate fell from 45 to 38. Both are compiler statistics. Neither measures game time.

The first grouped export fixture repeated two values. To challenge the result I changed the guest to write a distinct VGPR for every component of every generic row. All 32 components in the eight-row case have distinct SSA sources. Both arms passed the original 576-pair DXIL fixture checks. All 30 additional grouped comparisons still produced identical mesh and pixel machine words. In the GFX1201 default-width eight-row case the extra producers increased mesh instructions from 107 to 200 in each arm. The compiler saw the additional work. Grouping provided no static machine-code saving even with those extra producers. Keep that patch experimental.

## Reproduce

Use the same tools and environment as the main compiler screen. Run in a new scratch directory with Python assertions enabled. Set REVIEW to this directory, LINK to the source directory of the grouped vertex experiment, BASE to a clean #64 tree, and TOOL to the compiled RADV null harness. ORIGINAL is the scratch directory containing the synthetic SPIR-V files from both main compiler screens. CSV is the directory containing the four recorded tables.

```sh
python3 -B "$REVIEW/distinct.py" "$BASE" "$LINK" "$TOOL"
python3 -B "$REVIEW/audit.py" "$TOOL/probe" "$ORIGINAL" "$CSV" "$PWD/wide-control"
```

The final optional argument selects the distinct-component rerun. The independent audit recompiles the saved SPIR-V, checks the code and resource counts against the four original tables and the two included live-component tables, and prints the leader comparison. The pixel partners consume the complete declared generic rows, or only position Z for the other experiments. This tests compiler behavior. It never submits GPU work or measures Windows performance.
