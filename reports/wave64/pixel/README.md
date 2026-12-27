# Pixel-stage raw-buffer survey

This read-only script consumes one or more DXC pixel-shader listings. Python 3.10 or later and standard library only. Passing a trusted DXC binary reads compiled DXIL directly. No shader material is uploaded. Standard output contains JSON counts in input order without names, hashes, addresses or shader text.

```bash
python3 -B pixel_reads.py main.ll next.ll
python3 -B pixel_reads.py --dxc /path/to/dxc main.dxil next.dxil
python3 -B test_pixel_reads.py -v
```

For text input use the UTF-8 output of `dxc -dumpbin`. The tests build and validate synthetic HLSL with `dxc` and `dxv` on PATH. Only the two original HLSL fixtures pass through DXV. Mutated listings exercise parser behavior only.

## Reading the counts

* `raw_sites` counts rawBufferLoad calls in one pixel entry. Check this against independent disassembly counts first. Unrecognized syntax appears under exclusions.
* `by_source` uses BUNT root SRV conventions for t252 through t255 in space 1. Other fixed bindings, ResourceDescriptorHeap access with uniform or nonuniform descriptor index, unsupported properties including UAV, and unresolved sources have separate counts. A uniform descriptor index does not prove a uniform read address.
* `screened_sites` requires a raw-buffer SRV, normal 32-bit component masks and extract-only uses with no status, aggregate or out-of-mask consumer. The scan stops at each basic-block boundary, possible memory write, unknown operation or unsupported descriptor. A prior value must use the exact same handle SSA identifier, alignment and component type.
* `contained_sites` counts how many later reads the screen matched to an earlier retained load. `duplicate` matches all operands, `narrow_prefix` matches an earlier wider load at the same constant or dynamic SSA byte offset, and `interior_static` finds a narrower span wholly inside an earlier load at constant offsets. These classes are disjoint. No reordering, widening or rewriting is performed.

The current BUNT optimizer already performs equal-call elimination, dominated raw reads, contiguous non-overlapping coalescing, descriptor placement and trailing-mask trimming. Both 16712191 and 16716287 enable those passes. End-of-pipeline containment can expose a residual opportunity after coalescing and narrowing. The scan deliberately ignores algebraically equal address expressions, distinct handle SSA values, descriptor aliasing, mixed types, nonuniform heap indices and inter-block reuse.

Use this as a static count for the specific patterns only. No inference about executed pixels, memory transactions, latency, driver instruction selection, VGPR pressure or milliseconds is justified. Even a matched prefix or interior span requires proof of bounds and component behavior on the target GPU. Preserve status, coherence, alignment and write ordering. BUNT already documents a driver regression when a leading component was shifted in `narrow_raw_loads`. Start with exact duplicates, then inspect same-base prefixes only if frequent. A zero result should end investigation of this specific fast path.
