# Grouping consecutive vertex exports

**Decision — keep offline.** The compiler folded away the apparent advantage on every tested target. The two experiments preserve triangle indices, output counts, vertex positions and any field required by the paired consumer. Neither one changes the running engine.

### What changed

1. `group.patch` keeps the entire signature. It coalesces adjacent store-only branches on the same SSA comparison. The first exported row can be position. Every other row must have exactly the same guard and no intervening work. The patch checks predecessors, order, terminators, PHIs, call names and arguments before moving a store. The first arm appends the second arm in order. The shared exit still has two edges. The optimization is independent of host and guest wave widths. It targets 128/128/128 triangle meshes with NEW enabled. Its scope includes exact mode when the comparison shape matches, although every exact fixture here stayed unchanged. It removes the now-stale cached-source alias for shader.rs.
2. `pair.rs` is only injected into an external test build. It checks full float4 positions followed by an uncompressed, dense TEXCOORD prefix. The synthetic harness builds an output signature for an explicitly verified depth-only consumer or a validated pixel shader and drops only whole unconsumed trailing rows. It retains declared, unused inputs. Unknown, unsupported and truncated examples keep everything. It has no production cache integration. Do not equate missing, failed, indirect, or pending consumers with a depth-only draw. Production use would require post-replacement pairing, matching linkage, a bounded cache key including the consumer and revision, and all affected PSOs replayed.

### Evidence

- The private historical city census found all 192 TEXCOORD rows declared by the 25 paired pixel shaders. All 16 available masked variants also kept the needed rows. The three unused TEXCOORD rows across eight no-pixel pairs were each followed by COLOR. This strict trimming rule has **zero matches** in the sample. No title files are included.
- 576 pairs over two widths, three group sizes, 12 synthetic cases, four optimizer profiles and both count modes. DXV accepted all 1,152 generated mesh containers and the four DXC consumers. 44 grouping pairs changed, 532 retained identical bytes. On fixed Wave64 with mask 16712191, two, four, six and eight generic rows went from 49/61/73/85 to 45/53/61/69 DXIL statements. Splitting the six-row case across two conditions gave 73 to 63. All stores survived in order. In the separate linkage test the two-row input dropped from 49 to 32 for position only and to 41 for a one-row prefix. A full row represents 2,048 bytes of logical output at 128 vertices. This is no measurement of physical memory.
- `check.py` compares all observable store expressions, counts, index values and guarded paths using operand DAGs on acyclic, phi-free fixtures. Grouping also requires all non-branch statements in order and identical signature and feature chunks. It checked 176 path assignments for grouping and 264 for trimming. The independent graph review ran 78,720 traces. The separate Rust library tests with just the patch passed 185 with eight ignored. The MSVC-target crate check also passed.
- The [direct compiler check](../codegen/README.md) forced the partner shader to consume every declared row on the grouping path. Repeated source registers mean that several rows carry equal values. This fixture probes repeated guards, not the cost of computing many independent materials. Driver linking, register pressure and whole PSO eligibility could differ on Windows. The transform assumes defined guard values. The proof does not extend to an arbitrary volatile or undefined predicate.

### Reproduce

Use the [#64 harness](../../wave64/README.md) dependencies in a fresh external Linux directory. BASE is #64 and OUT is an unused path outside it.

```sh
python3 -B replay.py "$BASE" "$OUT"
python3 -B check.py "$OUT" > trial.csv
cmp trial.csv results.csv
```

[Independent mutation checks](../review_geo65/review.md) cover the Rust helper directly. Restore the original checkout and separate cache to roll back any experiment.
