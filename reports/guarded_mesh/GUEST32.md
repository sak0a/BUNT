# Preserving a guest Wave32 first lane in a native mesh shader

**Experimental. Hold before gameplay.** This draft builds on [BUNT #51](https://github.com/sak0a/BUNT/pull/51) at `af76d6111c164ad216b4a7aef3197980fc2e1afe`. The existing `JAXE_MESH_WAVE32=1` request reaches this code on AMD even when guarded counts are off. No launcher change. The request-absent control retains #51 behavior, including the potential first-lane error. It establishes byte compatibility only.

## Why thread 32 matters

A guest with two full Wave32 groups can have threads 0 and 32 as the first active lanes of their respective waves. On one physical Wave64, `waveReadLaneFirst(flat)` could return 0 for both. In the synthetic `readfirst` shader this changes the exported depth of thread 32 from 32 to 0. No image difference was measured. The fixture has degenerate geometry. [The validator also rejects a mesh WaveSize declaration](WAVES.md).

Use the guest's flat thread ID and prove that every guest lane reaches this single read with full EXEC. No host lane ordering assumption is needed.

* **Flat source.** The guest leader is `flat & ~31`. Lower the specific SSA result to that expression. No wave operation, additional barrier or scratch.
* **Other supported computed source.** Elect exactly those threads with `flat == (flat & ~31)`. Each elected thread publishes its own 32-bit value at `base + (flat >> 5)`. All threads reconverge for one group barrier with a shared-memory fence, then load their own guest wave's word. There is no reuse or back edge. A second fence is unnecessary. The broadcast stays on the GPU.
* **Storage safety.** Reserve before the first shared array declaration. Allow no guest storage or one verified non-aliasing `ds_write_b32` of flat at byte offset `flat * 4` with sufficient capacity. No guest reads. Exact counts can append two words only after the guest segment, with the original single sender and converged publication. Leader scratch comes last, one dword per 32 threads, within 28 KiB. Unmasked exports have a separate restricted move-only proof. The guarded count optimization still requires its original masks and zero guest storage.

The proof requires the existing native Wave32 allocation diamond, 32/64/128 threads, matching output maxima, constants-only layout, simple position and primitive outputs and restored EXEC. Scalar and vector identities are followed through the guest SSA. A backwards use check prevents reserving scratch for an unused result. The final module must still pass #51's post-optimization allowlist and wave flag checks. Diagnostic probes retain #51's narrower rule. Relay and compute emission have no new exchange.

A partial mask breaks the formula. When the prefix excludes lanes 0, 1 and 2, the first active lane is 3. The later masked read, a second read, an unused result, an aliasing store and an exhausted shared segment all keep their #51 output. Unsupported inputs with a retained width can still fail validation. Do not waive validation or skip the draw.

## Linux evidence

The original 84 otherwise-valid synthetic mesh cases are the same as #51. The three invalid position controls, two compute controls, six new computed-source positives and 15 new exclusion controls are counted separately per row. Every row below repeated with optimizer mask 16716287, unset and 0.

| Count mode, Wave32 requested | #51 passed | Draft passed | Remaining WaveSize failures |
|---|---:|---:|---:|
| Fixed | 69/84 | 84/84 | 0 |
| Guarded | 69/84 | 84/84 | 0 |
| Legacy exact | 21/84 | 39/84 | 45 |

The fixed and guarded rows regain the four storage shapes and the flat first-lane shape at three sizes. Exact also regains the unmasked `main` shape. The 45 holds are 15 shapes at three sizes. They include ambiguous or repeated requests, earlier exports, malformed writer or index calculations and count masks outside the proof. A separate exact-output check found that `wide` can declare 65 primitives and write 64, and `v_hole` can declare 64 vertices and write none. `p_hole`, `bad_shift` and `other_word` also had incomplete writes on selected inputs. Simply removing a validator diagnostic would leave those output problems. No real shader distribution is inferred.

* Rust 1.98.1, Linux x86-64, DXC/dxv 1.10.2611.19. The parent reproduced all 1,602 earlier outputs across both request settings before evaluating the additional fixtures. This draft matched all 990 request-absent outputs including controls. Both compute widths stayed valid. All 54 observations of the unused result matched the parent.
* Both new computed-value shapes passed at all three group sizes in every mode. `leader.py` interprets the disassembled DXIL, checking complete vertex values, primitive order, count fields, LDS owners, addresses, payloads, convergence and read epochs. It covers empty, unequal, boundary and saturated counts. In all, 81 listings passed 1,134 group evaluations and 96,768 lane executions. At mask 16716287 all 102 deliberately altered listings failed the checks. The unoptimized checker removes only verified unused offset calculations and normalizes constant bitcasts for its interpreter.
* Independent review checked the exact publication, shared bounds, SSA liveness, unsupported probes and the absence of a stale block after the conditional store. A separate flat-ID Z evaluation over adversarial host layouts found a discrepancy on 459 of 522 repeated layout/configuration checks on #51 and zero on this candidate. This is a stress test of the expression and a model of host ordering. The proportions have no frequency interpretation.
* The ordinary Linux shader suite using the link shim passed 185 with eight ignored. Shader tests type-checked on Linux for `x86_64-pc-windows-msvc` with `blake3/pure`. No driver execution, real reference cache, linked pipeline test, image comparison or title timing was available.

## Cost and priority

At 16716287, counting static DXIL entry instructions including terminators, the flat example stayed at 28 fixed/guarded and 64 exact. The simple `flat | 7` broadcast changed 29 to 36 fixed/guarded and 65 to 73 exact. With a guest store it changed 32 to 40 and 67 to 75. Each broadcast cost one additional barrier and 4, 8 or 16 bytes of shared storage for 32, 64 or 128 threads. The four original shared cases changed no instructions, shared allocation or barrier counts. These figures do not predict ISA, occupancy, frame time or FPS.

Confidence is high for the synthetic validation and bounds checks. Real coverage, visual behavior and performance are unverified. The first implementation deliberately pays the broadcast cost for computed operands. A later optimization could evaluate a small pure expression directly at the leader ID. Require evidence that a real paid shader uses the exchange first.

## Reproduce

This is the historical #53 experiment. Use the script at commit `8071dbcfcc8f17db297c3461dcef493fac2ebab2` for these results. See [the new comparison](REPAIR.md) for the current harness and cost changes.

Use the [Linux prerequisites](README.md#reproduce-in-linux-scratch). From the draft checkout use clean external directories and a locally available #51 parent. The harness injects the same guest fixtures into isolated copies. It caches validator outcomes only for identical container bytes.

```sh
scratch=$(mktemp -d)
git worktree add --detach "$scratch/parent" af76d6111c164ad216b4a7aef3197980fc2e1afe
for mask in 16716287 unset 0
do
    python3 -B reports/guarded_mesh/wavecheck.py "$scratch/parent" "$scratch/wave-$mask" --mask "$mask" || exit 1
done
```

Read `wave-*.json` and `leaders-*.json`. Success prints HOLD because the suite checks that unsafe cases stay excluded. The all-shaders validation gate remains closed.

## Before a route

Privately inventory the same snapshot with #51 and this draft in separate worktrees. Compare fixed and guarded with the request absent and enabled in fresh processes. Require complete inputs and matching guest and allocation classifications per reference. Review every changed module, especially any lost wave or quad operation, for the specific producer, leader, synchronization and export chain. Stop on missing proof, invalid DXIL, pipeline failure, changed counts, missing geometry or no relevant paid draws. Only after linked PSO and image checks consider matched warm city and quiet runs. Check occupancy and barrier stalls separately. Keep the launcher settings identical. The keyed lowering source changes cache identity even for unforced cases. Retain the original binary and matching cache snapshot for rollback.
