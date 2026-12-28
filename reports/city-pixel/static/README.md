# Screen a frozen set of submitted pixel DXIL

This is a read-only screen for the [BUNT #69 experiment](https://github.com/sak0a/BUNT/pull/69) on `baacf406cd04531b47001e67d7bddc84e809f4d5`. The question is whether a single final draw constant might replace two metadata reads and index arithmetic. **A match never approves a shader replacement.** The #69 compiler fixture admits only two named synthetic programs under its explicit test conditions.

Use Python 3.10+ and a trusted DXC matching the emitter. Run from this directory. Keep a single arm's **private** capture outside the checkout. Use a fresh, complete, quiescent directory containing only the selected final pixel variants. With `dxc` on PATH and `capture` set to that directory, run

```sh
python3 -B screen.py "$capture"
```

The CLI reads flat `*.dxil` files by default. It counts unique SHA-256 digests of the exact bytes once within the supplied set, even if names differ. Summaries contain no names or identifiers. Pass `--dxc` for a trusted executable and `--glob` for a different file pattern. Keep masked and ordinary denominators separate. A missing, unsupported or corrupt input invalidates a complete census. Independently reconcile the expected file and draw counts. A directory cannot establish completeness.

## What gets counted

- `raw_sites` counts calls, including other resource kinds. `pairs` counts disjoint scalar t255/t253 reads in space 1 with matching block and byte offset. The detector requires singleton raw SRV handles, f32 or i32, mask 1, alignment 4 and identical offset SSA ID or literal. It does not merge equivalent expressions. `has_pair` counts unique programs with at least one such pair.
- `root_pairs` narrows this to a 16-byte b0, row zero, with `(b0[1] & 1023) << 2` supplying the metadata address and the stride multiplied by `b0[0]`. `has_root_pair` counts unique programs containing this pattern. The loose counts can include extra accesses, intervening effects or unrelated uses. These tiers differ from the #67 V1/V2 translation gates.
- `shape` requires exactly one pair, one related scalar f32 payload, an exclusive index and slot, the original multiply, add, overflow selection, AMD null/CBV guard, clamped load from the same uniform heap slot, zero on skip and an output depending on that load. A discard must use the expected b0[3] quad calculation. Root aliases, extra raw accesses, escaping intermediate results, unsupported calls, other side effects and unfamiliar control flow are excluded. Remaining categories give the first failed check for a program. `masked` in the Python API records a discard call, meaningful as the tested mask only on a strict match.

For the draw join, call `screen.scan(path, dxc)` locally. Use `sha256` to confirm the selected final bytes and `reason == "shape"` for the static gate. Keep digests private. Reject unmatched captures and variant disagreements. An ordinary `JAXE_SHADER_SAVE` dump is [written before replacement](https://github.com/sak0a/BUNT/blob/baacf406cd04531b47001e67d7bddc84e809f4d5/crates/jaxe-gpu/src/pipeline.rs#L218-L239). A guest filename, a saved pipeline recipe and the selected masked bytecode are different evidence. Byte-identical outputs can belong to guests with different wave widths. Require independent proof of profile, guest wave, root placement and ownership at the actual draw.

This parser assumes genuine validated BUNT output in DXC's listing format, not arbitrary LLVM or a proof of equivalence. Numeric labels, the exact 16-byte row, a single guard diamond and specific operand order and widths deliberately narrow the search. Larger shaders with one useful embedded access may miss this screen. Other PS layouts, register packing, compiler revisions, repeated payload accesses or unrelated loads need separate review. A zero eliminates only this narrow pattern in the verified sample. A hit still needs independently proved immutable descriptors and safe bounds. Draw cost includes other stages and stalls. Static counts alone cannot predict milliseconds or FPS.

## Reproduce the offline controls

Set `checkout` to a full #69 checkout and `emit` to the output of `reports/pixel-root/emit.py`. Set `out` to a fresh external directory. The native check requires Linux, Rust 1.98.1, a C compiler, cached Cargo dependencies and DXV. DXC/DXV version 1.10.2611.19 was used here.

```sh
python3 -B check.py "$emit"
python3 -B native.py "$checkout" "$out"
```

Across 48 original PS outputs the four strict occurrences were two distinct DXIL programs, each shared by Wave32 and Wave64. The two #69 rewritten programs lacked the pair. All 26 negative listing mutations were rejected. Renumbering preserved the match. The CLI deduplicated identical copies and refused a broken file.

The independent native control changes the real GFX10 guest fixture, invokes BUNT's translator and validates 16 DXIL containers with DXV. Eight matched, including reordered exports outside the pinned shader set. The other eight still had a root pair, but exposed the old index or slot through a separate color channel. All eight failed the strict screen. No title assets, game captures or native GPU execution were used.

### Independent signature control

The initial scanner assumed input ID 0 contained the position. The translator preserves the input signature order, and its quad mask uses the element of semantic kind 3. A preceding TEXCOORD moved SV_Position to ID 1. Both real masked shaders unexpectedly failed the original screen. A deliberately edited listing with a mask computed from TEXCOORD passed the same screen. The edited listing was a parser control only.

The updated detector locates the position in BUNT DXIL metadata and requires both coordinate reads to reference that element. Run `python3 -B position.py "$checkout" "$new_external_directory"` from the same directory as the static detector, using the native check prerequisites. All 16 altered BUNT outputs passed DXV. Both wave widths passed for masked and ordinary indexed cases, while the 12 remaining programs failed the root check. Four manipulated listings with missing or incorrect position inputs failed. The original 48-control suite and negative controls also passed.
