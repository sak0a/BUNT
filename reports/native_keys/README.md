# Caching clip depth in BUNT's native mesh emitter

The guarded-word experiment extends [#42](https://github.com/sak0a/BUNT/pull/42) at bf5ea53. That study extended [#39](https://github.com/sak0a/BUNT/pull/39) at a3c0179 with integer simplifications and a matched ordinary shader. That study extended [#37](https://github.com/sak0a/BUNT/pull/37) at 217e0f7 with fused index checks. The previous experiment extended [#36](https://github.com/sak0a/BUNT/pull/36) at 1584f81 with compact keys and a [private replay experiment](replay/README.md). It builds on [#32](https://github.com/sak0a/BUNT/pull/32), [#34](https://github.com/sak0a/BUNT/pull/34) and [#35](https://github.com/sak0a/BUNT/pull/35) on BUNT 703aff4. This experiment takes synthetic GFX10 mesh programs through the native Rust decoder, structured IR, resource and I/O analysis, lowering and DXIL writer. It can change primitive order within a single thread group. It leaves draw calls, group count, primitive count and vertex positions alone.

**Keep this offline.** The compiler has no proof of draw state, sample behavior or pixel shader purity. No gameplay, GPU timing, field coverage or visual parity claim follows from these tests.

## How to reproduce

Use Linux with a C compiler, Python 3.10+, Rust matching the checkout and the locked dependencies of jaxe-shader and jaxe-tracy already available to Cargo. Put Microsoft's Linux dxc and dxv on PATH with their libraries accessible. Tested with Cargo 1.98.1 and libdxcompiler 1.10.2611.19. Run from the repository root.

```sh
out=$(mktemp -d)
python3 -B reports/native_keys/run.py "$out/proof"
python3 -B reports/native_keys/summary.py "$out/proof"
python3 -B reports/native_keys/fallback.py "$out/fallback"
python3 -B reports/native_keys/replay/verify_native.py "$out/proof"
for dir in . reach capture replay; do
  python3 -B -m unittest discover -s "reports/native_keys/$dir" -v || exit 1
done
```

[run.py](run.py) requires a new output directory outside the checkout, without spaces. It copies two crates, reduces the workspace member list, checks the two emitter source hashes and attaches the [Rust pass](../../crates/jaxe-shader/tests/mesh_keys/pass.rs) in the scratch copy. The two test hooks run after single_latches and before bitcode serialization. Leaving those edits in src would change cache identity even inside a test gate. In particular Polaris hashes raw translator sources. No production source, translation rule, launcher setting or stored pipeline changes. Ordinary cargo test does not discover this nested fixture. The Linux object supplies abort-only symbols for the unused Win32 loader. Every emitted file is validated separately by dxv and disassembled by dxc.

Each setting runs in a fresh process. The output contains synthetic DXIL, dumps, hashes, per-program counts and probe results. It never needs a game file. The Rust [fixture](../../crates/jaxe-shader/tests/mesh_keys/fixture.rs) supplies the position-only output signature directly. The unmodified arm uses the same native lowering and writer with the experiment disabled.

## What executes

1. Inspect the final shader before changing any IR. Accept only one returning block with fixed equal thread, vertex and primitive counts of 32, 64 or 128. Require one flat lane owner, the original zero initialization and exactly one final triangle write. Require all four position components once. Refuse existing shared storage, fast flags, exact-count mode, primitive or extra outputs, unknown calls, control flow and memory effects outside the narrow allowlist.
2. Store one key for each vertex in thread-group shared memory. For finite in-frustum positions accept only w in {1, 2, 4, 8} and z/w exactly k/16 for k from 1 through 16. The positive IEEE-754 bits sort as unsigned integers. Subtract the exponent bias for w, bound the result and test the discarded significand bits. Mask the shift count even on invalid lanes. Zero means unknown. Compared with #35 this includes w=8 and excludes zero depth.
3. Pack the three final decoded indices into one word in a separate bank. Repeated or out-of-range indices get a zero word. Keep the unmodified tuple for fallback. The cache uses 8 bytes per lane, 256 to 1,024 bytes per group, with no transfer to the host. There is no reuse between groups or frames.
4. After one unconditional group barrier each lane reads its adjacent partner's word and six cached keys. Require equal nonzero keys at all three corners of each primitive. A shared vertex therefore prevents a swap. Use opposite strict tests by lane parity and reverse both for GREATER. Both lanes either exchange whole triples or leave them alone. Preserve the initial clear and replace only the final index export. Distinct indices can still describe a triangle of zero area.
5. The late arm publishes the key in the epilogue. The early arm publishes immediately after the final position store, before loading the root word used to prepare primitive indices. All original instructions remain in order. This scheduling test was prompted by [qfv's mesh output placement](https://github.com/lewisdoesstuff/qfv/blob/72f5484969f27368f367fdb7564ebb40e36271f6/crates/victory-vk/src/shader/mesh_hoist.rs#L1-L37). Here only the new key computation and store move. Review of [LMB's common-exit checks](https://git.gtahub.st/larp-more-better/larp-more-better/src/commit/8e9044a022072158ce0f7ff0b7ecd2151727cf10/crates/larp-shader/src/emit/bitcode/mesh_fold.rs#L13-L37) and [Jaxe's loop-limit behavior](https://github.com/Dexterzoo/Jaxe/commit/3a4c7ff6600f72afcff6c7cfd377c61fa08faa32) reinforced the one-block restriction. A generated exit can bypass a newly inserted barrier even if the guest had none.

### Compact early keys

The [compact arm](../../crates/jaxe-shader/tests/mesh_keys/compact.rs) keeps the acceptance rule and output format. For permitted w, exponent subtraction gives the float bits of z/w. Subtract the bits of 1/16 and require an unsigned difference at most 32 × 2²⁰ with the bottom 20 bits zero. Among those 33 possible offsets a single constant selects exactly 0, 8, 12, 16, 18, 20, 22 and 24 through 32. Offsets 0 and 32 share a bit because both are valid. The shift is always masked. A zero key remains unknown. Every nonzero key shares set bits 0x3c000000, so a single AND and comparison rejects either sentinel.

When all three final corners have a provable unsigned upper bound on the same SSA value, the owner reads the keys directly. Repeated corners still invalidate the tuple. An unproven bound retains the original guarded pack and reads. Unit tests reject different SSA values, loose limits, AND predicates and nonzero fallback. The guarded control-flow fixtures refuse earlier. They do not measure the cost of the accepted fallback path.

### Fusing the final corner checks

The [fused arm](../../crates/jaxe-shader/tests/mesh_keys/lanes.rs), called `lanes` in the runner, only runs on top of the compact early test. It uses no lane shuffle and makes no assumption that consecutive group threads map to consecutive hardware lanes. Private replay bundles still select the compact arm from #37.

For a matching final export, fold the sign check and the three unsigned bound checks into a mask on the original packed word, following [#31](https://github.com/sak0a/BUNT/pull/31). Require a complete 15-operation suffix with the same source, masks, shifts, bound, comparisons, OR chain, zero sentinel, tuple order and no subsequent uses. On a mismatch leave the compact implementation intact. The group's size N is a power of two. For each of the 10-bit fields, the invalid bits are the old width mask AND the complement of (N minus one). The mask also rejects bit 31 and ignores bit 30. Rejecting clears the whole word before extracting each field's low log2(N) bits.

| Source of reduction | Fewer DXIL entry instructions |
|---|---:|
| Final packed-word test and three unsigned extracts | 9 |
| Unsigned maximum for the two absolute clip coordinates | 1 |
| Five-bit grid shift and seven-bit peer field extraction | 2 |
| Two unsigned multiply-adds packing three bounded indices | 2 |

The nine guard instructions could also be saved without caching keys. Only five come directly from optimizing the extra key and pair work. For a cost comparison against unmodified rendering, include the same guard optimization on the control where possible. Do not add a separate #31 gain to this result.

### Folding common arithmetic and comparing adjacent owners

The [fold arm](../../crates/jaxe-shader/tests/mesh_keys/fold.rs) adds `JAXE_TEST_FOLD_KEY=1` to the fused configuration. It requires the complete suffix proof. A failed match keeps the previous compact fallback. The following counts are static differences on the 128-thread mixed fixture.

| Change | Entry instructions removed | Also applies to the ordinary shader |
|---|---:|---|
| Reuse the production Countbits matcher when the input bound is at most 32 | 6 | Yes |
| Replace three shifts with one mask on the bounded thread ID | 2 | Yes |
| Replicate a proven ten-bit value into three fields with an unsigned multiply-add | 4 | Yes |
| Combine the grid membership bit and the invalid bits with one unsigned comparison | 1 | No |
| Use a bounded signed difference to compare adjacent depths | 2 | No |

The repeated value must be below 1024 so multiplication by 1 + 2¹⁰ + 2²⁰ cannot generate a carry within the replication. Addition of the root word still wraps across the entire word. Check this value before culling. Otherwise two different invalid words can look identical after the guard clears them.

The invalid bit word is unsigned. It is smaller than the membership bit exactly when it is zero and membership is one. Every generated key is between 0 and 0x3f800000, so subtraction cannot overflow a signed 32-bit value. An unsigned multiply-add with the group index and 2³¹ toggles the sign bit on odd owners. A strict positive test therefore selects opposite orders. For equal keys the two results are 0 and INT_MIN, both rejected. Greater depth reverses the subtraction. Keep the existing nonzero, distinct-corner and equal-depth-per-triangle checks.

The ordinary control adds `JAXE_TEST_FOLD_BASE=1` to the fold arm. It uses the same common arithmetic and index guard, emits the original ordered tuple, and skips all shared memory and sorting. A missing fold request returns before suffix removal. An unmatched suffix also leaves ordinary geometry untouched.

### Sharing the guarded index word

The `share` arm adds `JAXE_TEST_SHARE_KEY=1` to the folded configuration. [The test hook](../../crates/jaxe-shader/tests/mesh_keys/pass.rs) requires the full suffix match, the bound proofs and folding. A mismatched export stays on the earlier path. Ordinary requests return before the shared-key changes. No runtime setting is added.

| Change specific to the sorting path | Fewer mixed entry instructions | Fewer tie entry instructions |
|---|---:|---:|
| Reuse the i32 source of an exact inverse position bitcast | 3 | 2 |
| Extract a bit from the reversed grid constant at the bounded five-bit index | 1 | 1 |
| Reuse the guarded word with seven bits kept at each ten-bit stride | 1 | 1 |
| Combine the rejected-peer and unknown-depth checks | 1 | 1 |

The original cull and bound tests run before masking the guarded word with `0x07f1fc7f`. Masking first would conceal an invalid corner. Copying all bits after the guard would retain padding or edge bits in the last peer index. Both the writer and reader use offsets 0, 10 and 20. Repeated corners still publish zero.

Let `p` be the peer word and `a` and `b` be the two cached keys. Unsigned `(p - 1) < (a & b)` rejects zero p by wrapping to UINT_MAX, and rejects either zero key. For two valid keys, the common bits include `0x3c000000`, strictly above any permitted packed word. This shortcut depends on the exact key domain, sentinel and packing. Do not generalize it to arbitrary floating-point values.

The 128-lane mixed case now costs **104 versus 36** ordinary entry instructions, 68 extra. The tie comparison is **101 versus 32**, 69 extra. Both policies, depths and all three group sizes showed the same reductions across 24 rewritten modules. The tie live-name sum went from 642 to 620. An earlier schedule raised the peak to 14. Forming the triangle equality conjunction before testing peer validity kept the final peak at 13. Stores, loads, group storage and barrier count are unchanged.

Each corner policy also compares 12 groups with 448 adjacent slots against the folded implementation to stress padding, culls and zero sentinels. An independent reviewer checked the grid, peer test and both corner widths at all group sizes as bit-vector equations. Deliberately broken masks and peer bias failed. Separate arithmetic-only LLVM 19 probes for gfx1030, gfx1100 and gfx1201 generated identical machine instructions for the inverse-bitcast example. Consequently the six fewer DXIL instructions may represent fewer than six machine operations saved. Those probes did not compile a complete mesh pipeline.

High confidence in the static counts under the tested settings. Low confidence in a net GPU benefit. Integrating a sorting pass would be complex and still depends on real draw eligibility. [#43](https://github.com/sak0a/BUNT/pull/43) makes the existing exact-count option a higher priority for a hardware trial. **Do not stack the two.** This fixture deliberately refuses exact counts. Train both cache populations, verify which PSOs actually emit dynamic counts and measure city and quiet regions separately before prioritizing more fixed-count shader work.

## Evidence and limits

[check.py](check.py) interprets the disassembled straight-line subset and rejects unknown instructions. It compares all four position bit patterns, slot ownership, original clears, exact ordered triples, winding, culls, shared addresses and values against independent arithmetic. Inputs exercise whole-word carries, both corner masks, reversed winding, culls, repeated indices, out-of-range indices, slopes and ties. For each ordering variant the checker also substitutes the same 512 hypothetical positions at the key bitcasts. The exact rational reference accepts 137 and rejects 375. These substitutions are model tests.

A second paired test reuses 6,144 modeled position inputs, 4,483 accepted and 1,661 rejected. It exercises every ordered pair of grid depths, all 33 lookup bins for every allowed w, bit mutations and invalid exponent combinations. For each policy the early and compact disassemblies agree with the exact-rational oracle over 720 groups and 20,224 adjacent pair positions. A deliberately enabled invalid bin can escape the original 512 probes. [test_check.py](test_check.py) checks coverage and rejects inconsistent owner and partner reads.

[pixels.py](pixels.py) uses four points strictly inside the four sectors of the fixture square. It tests depth and the winning original ordered triple after **every pair**, including slopes, under strict LESS and GREATER with no culling or bias. Each group starts with a clear depth. Controls include reversing a tie, repeated geometry already occluded and different indices at the same projected position. The model omits actual raster precision, derivatives and driver scheduling.

| Edge flags | Depth test | Adjacent pairs | Exchanged | Of which zero area | Exchanges saving a probe write | Writes before | Writes after |
|---|---|---:|---:|---:|---:|---:|---:|
| 0 | LESS | 13,824 | 1,020 | 12 | 49 | 368 | 270 |
| 0 | GREATER | 13,824 | 648 | 24 | 30 | 326 | 266 |
| 1 | LESS | 13,824 | 2,588 | 12 | 91 | 554 | 372 |
| 1 | GREATER | 13,824 | 648 | 24 | 30 | 440 | 380 |

Each row uses the same 369 deliberately constructed mixed-depth group inputs, including invalid primitives. A separate 369 tie inputs per policy keep every slot unchanged. Do not pool policies, schedules or depth directions. One group can contain many exchanges with no change to depth traffic. Nothing here measures real pixel shader work.

### What the compiler added

Two corner policies and eight modes produce 528 validated files including repeated controls. Each policy produces 12 rewritten modules per active arm, 144 total. Short primitive counts and guarded execution account for 120 unchanged candidate comparisons across six active arms and both policies. Exact counts and fast math account for another 88 unchanged comparisons. All refusals are byte-identical to their corresponding unmodified arms.

| 128 lanes, mixed depth, default corner policy | DXIL bytes | Entry instructions | Peak live SSA names | Sum of live names over instruction steps |
|---|---:|---:|---:|---:|
| Unchanged | 2,688 | 57 | 6 | 213 |
| Late key | 3,380 | 163 | 14 | 1,238 |
| Early key | 3,376 | 163 | 13 | 1,119 |
| Compact early key | 3,256 | 139 | 13 | 865 |
| Fused compact key | 3,380 | 125 | 13 | 775 |
| Folded compact key | 3,284 | 110 | 13 | 670 |
| Shared guarded word | 3,244 | 104 | 13 | 642 |
| Matched ordinary, separate control | 2,636 | 36 | 5 | 105 |

Both directions produce the same static counts here. The runner checks the order of the actual stores relative to the constant-buffer load. It counts instructions in the straight-line disassembly including the return. A backwards walk counts numeric SSA names needed before each instruction, treating each value as one name regardless of type or width. The compact arm removes 24 of 163 entry instructions (14.7%) or 24 of the 106 instructions added by #36 (22.6%). It still adds 82 instructions over the unmodified shader. All six ordering arms include two shared stores, seven shared loads and one barrier. The fused arm removes 14 more entry instructions (10.1% versus compact), leaving 68 over the original. The 128-lane tie case drops from 159 to 135 to 121. The default 128-lane mixed DXIL container grows by 124 bytes versus compact, or 120 bytes with edge flags enabled. Intrinsic declarations also occupy space. No live-name peak reduction was observed versus compact. The driver may remove or reschedule operations. Only compiled machine code can establish register use, and only measurement can establish a win.

The earlier folded comparison is **110 versus 36**, a cost of 74 extra entry instructions. Only three of the 15 instructions removed from 125 are specific to key or pair work. Compared with the unmodified fixture, the folded ordinary control also includes the nine guard savings from #39. The tie case now costs 106 versus 32. All 462 binaries from #42 reproduced exactly. These figures describe a synthetic integer pattern and a particular compiler profile.

For each policy the folded arm tests all 289 ordered combinations of the 16 allowed keys and the unknown sentinel across 64 pairs per group. It leaves 1,024 ties and 2,112 unknown pairs alone and predicts 7,680 exchanges per direction. The guard sweep covers 73,728 adjacent pair positions per policy.

The fused and compact comparison includes additional guard inputs under each corner policy. The sweep covers each possible 10-bit value at each corner with the other fields in bounds, the four high-bit combinations, whole-word carries and reverse order. This does not exhaust every combination of three fields. Run [verify_native.py](replay/verify_native.py) without a mode to compare all four sets of interpreted fixtures to the geometry classifier. Its pixel shader, counters and replay controller remain test doubles.

A separate [fallback regression](fallback.py) commutes the final OR in scratch IR. It preserves the direct compact bounds proof but defeats the exact suffix match. Run `python3 -B reports/native_keys/fallback.py "$out/fallback"` from the repository root. All 24 accepted cases fell back to identical compact bytes on this shape. Thirty refusal filenames stayed unchanged and dxv validated 166 distinct modules across 1,254 outputs. The matched ordinary arm agreed on 6,852 group inputs. An adversarial review found an earlier ordinary fallback could silently sort. The suite now checks that all 144 affected ordinary requests retain their corresponding original bytes when the suffix is commuted, lanes are unavailable or the fold is disabled. This suite is separate from the 528-file matrix.

### Profile boundary

The synthetic comparison keeps the settings of #39. With the modeled RDNA4 optimizer value 16716287 the original input can already contain unsigned bitfield extracts at offsets 10 and 20. The checked-in pass refuses those calls. It also cannot claim the Countbits saving when the optimizer has already removed it. A separate offline experiment recognized the two exact extracts, requiring the same source, widths, shifts and remaining guards. That extension stays outside this patch. The checked-in pass therefore refused all 24 would-be rewrites in the separate optimized diagnostic. The 104-instruction result is not deployable evidence for an RX 9070 XT.

The [WaveSize path](../../crates/jaxe-shader/src/emit/lower.rs#L3914) is another independent variable. In a separate check Linux dxv 1.10 rejected WaveSize on the annotated mesh controls and variants, including untouched originals. Keep that validation failure visible. No driver rejection, occupancy result or reason to change a launcher default follows from it.

## How many draws could qualify?

Start with the [capture and private bundle guide](capture/README.md), then the [event and pixel counter guide](replay/README.md). Both tools operate outside the runtime. Only the explicit private bundle workflow saves translated shader files. Replay may perform substantial diagnostic readbacks. No readback is added to the mesh candidate.

The [pass-index reader](reach/README.md) counts observed command records for two full mesh/pixel pairs and keeps alternate water separate. It requires the actual submission index and independently verified frame labels. Timing stretches cannot supply those counts. A command record, a group, an adjacent pair and a sample passing the depth test are different units.

To screen the two mesh IDs from [amd_lod.rs](../../crates/jaxe-shader/tests/amd_lod.rs) without emitting a candidate for either, add `--cache "$PRIVATE_CACHE"` to run.py with a fresh output directory. The optional [observer](../../crates/jaxe-shader/tests/mesh_keys/screen.rs) reads an owned VICPSHD1 file, rejects partial records and records larger than 64 MiB, and compares ordinary and observed DXIL byte for byte. It uses RX 9070 XT model selection, wave limit 64, mesh wave32, native half and mask 16716287 with default counts. This approximates a translation profile only. Missing programs, failed translation and ambiguous finalizations remain unknown. Keep inputs and results private. The private-cache path has only been exercised on empty and synthetic framing controls.

A structural failure excludes that mesh for this version and profile. A structural pass only warrants further measurement. Require the exact bound pixel variant, ordinary D32 depth testing and writes, matching viewport, stable inputs, unblended opaque replacement, no primitive identity use, shader depth output, stencil changes, coverage changes, side effects or ordering dependencies. Reject uncertain clipping, precision and ties. The grid and signature are intentionally restrictive. Ordinary perspective geometry may produce no keys at all.

Before any rollout, measure actual candidates, visible overlap and avoidable sample work in a diagnostic run. Then remove diagnostics and compare ordinary, late, early, compact, fused and folded variants separately with matched caches and the same route. Inspect native ISA, occupancy, LDS traffic, spills, depth and color planes, motion, masks, frame-time tails, stability and device loss. Any visual difference or stability regression stops the trial. A barrier and extra memory operations can make the candidate slower even with fewer depth writes.
