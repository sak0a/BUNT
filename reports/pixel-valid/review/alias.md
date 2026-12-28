# Independent replay of two valid descriptor banks

The [replay](alias.py) revalidates the three DXIL pairs, recompiles them for offline GFX1201 SSBO use, and independently counts assembled instructions. It also exercises the two revised ABIs with a software Vulkan driver using a 2,048-entry descriptor bank. Every access remains inside a live 256-byte view. Both banks contain distinct values.

| Masked shader | Static instructions | Valid access, some live lanes | Empty execution mask |
|---|---:|---:|---:|
| #69 | 38 | 33 | 20 |
| Shader masks slot | 32 | 28 | 20 |
| Host masks slot | 31 | 27 | 20 |

The latter columns count instructions on a path through compiled basic blocks, including the final export and termination. Both revisions still branch when the discard empties the execution mask. A whole empty wave takes exactly the same 20-instruction path length in all three versions. No cycle count, branch frequency or Windows execution can be inferred.

In [the software test](alias-results.txt) the writer supplies slot s + 1024 to the retained-mask variant and s to the host-mask variant. Across six slots, three offsets, sixteen masks and both shader shapes, 576 matched pairs agreed. Feeding the unchanged packet to the host-mask version then addressed the wrong bank on every visible draw, 558 of 576. The remaining 18 were fully discarded and had identical images. Validation emitted no error. A valid but wrong descriptor can silently defeat visual parity. Prefer the retained mask unless exclusive, normalized packet publication can be proved.

After generating the parent kit's output, run the following in a fresh external directory. Use Python 3.10+ and the same DXC, Vulkan validation, llvmpipe and RADV versions used there. The offline checks pin compiler-specific assembly labels and paths.

```sh
python3 -B "$review/alias.py" "$repo" "$kit" "$out" "$pixel_tools" "$LVP_ICD" "$RADV_ICD" "$(mktemp -d)/banks"
```
