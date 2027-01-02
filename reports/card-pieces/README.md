# Dispatch once per touched 64 KiB piece

This standalone scratch experiment targets [BUNT 703aff49](https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L11743-L11884). No application or setting changes are required to run the check. Keep the patch outside production.

## Why it might help

In one submission, two disjoint declared byte ranges can intersect one piece of the same host copy. BUNT already joins overlapping bytes, and later [reconciles all flags for a piece](https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L6137-L6147). It can still run two compare groups over the entire piece plus two fetch groups. The latter need not both transfer data. Many ranges in the same piece amplify the redundancy. [Xenia](https://github.com/xenia-project/xenia/blob/95a5c3ee250f80c3b9d139658649d9ffb6db3eec/src/xenia/gpu/shared_memory.cc#L354-L414) illustrates a related technique of building runs of pages still requiring work. Xenia handles uploads. Here the scheduling unit is the existing BUNT compare piece. No page validity or ownership is imported from Xenia.

[The patch](one-piece.patch) joins only touching or overlapping piece runs for the same retained shadow and skew in one complete in-flight plan. Each original declaration reads the flag and ticket for its piece. CPU merge intervals remain unchanged, including all holes. Earlier and later flights never share results. The old result reservation, dispatch count limit, pre-compare and inter-pass barriers, lifetime, fallback and ticket protocol are retained. The plan keeps holes in its result allocation. It does not reclaim capacity. It costs an extra CPU walk and an extra field per range.

## Reproduction

Use Linux with Python 3, Git and Rust 1.98.1. From this directory pass the root of a clean source checkout containing the baseline GPU files. The script applies the patch to temporary copies and extracts the Rust planner, span logic, piece offsets and ticket mark update. A reference-counted integer stands in for a live shadow. The checks compare piece sets, slot mappings, alignment, byte windows for all/none/mixed flags, distinct owners, declining partial plans and repeated mark advancement near wrap. They do not execute the shaders, native command recording, or the real ticket allocator.

```sh
python3 -B verify.py "$checkout"
```

10,000 seeded plans and nine boundary skews passed. Four intentional defects were detected. With 128 isolated 16-byte writes inside one aligned 64 KiB piece, each pass schedules one group instead of 128. For 128 writes on separated pieces each retains 128. This is a stress example. Actual city exposure, PCIe traffic, device health, frame time and visual equivalence are unknown.

## Flight completion and cross checks

An independent reviewer supplied [a second fixture](landing.rs) that runs the actual in-flight landing and ticket retirement functions with modeled GPU data. It alternates two owners across two plans, poisons unused outputs, injects a region from a newer fetch, varies forward and reverse issue order, and exercises four skews, five initial ticket marks, three capacities and four change patterns. The mark and expected bytes are checked at the merge boundary. The 480 schedules produced 206 valid landings and 274 clean refusals with no partial merge. The refusal cases exercise the decision to fall back. The separate fallback copy itself, the final update of guest memory and concurrent GPU writes are outside this harness.

Use an external temporary directory outside a Git working tree. Set `checkout` to an absolute path. The Rust cross check also requires Bash, Cargo, the `x86_64-pc-windows-msvc` Rust target and cached locked dependencies.

```sh
python3 -B landing.py "$checkout"
bash cross.sh "$checkout" "$(mktemp -d)/build"
```

[The cross check](cross.sh) archives HEAD into a new directory and verifies the reviewed sources. Both the unmodified planner and the candidate passed Rust type checking for jaxe-gpu tests with bench, diagnostics and pure Rust BLAKE3. Only this disposable tree skips D3D12MA and SEH compilation. The patch changes every eligible plan in that tree. It provides no live runtime switch or native executable.

## Decision

High confidence in planner coverage for these cases, medium implementation risk and unknown payoff. First count the original and proposed groups and dispatches per frame in a separate city diagnostic, with a quiet control, without changing actual submissions. Use a thread-local or batched counter. Leave `JAXE_GPU_TIMING` **unset**. [Its presence disables late submission](https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L5994-L5997) and bypasses this route. Stop if duplicate groups and adjacent dispatches are rare or the pass is off the critical path. Before adoption check D3D12 GPU output and ticket behavior with deliberately separate writes and CPU-owned holes, overlapped submissions on both queues, forced overflow, fallback after newer sends, sentinel tickets, reset and device loss. Validate visual/streaming behavior and uninstrumented matched warm performance separately. A difference in transfer count alone never establishes a time saving. Roll back by discarding this scratch copy.

A [separate observer and procedure](diagnostic/README.md) implements this first count on the baseline. Apply only that diagnostic to a fresh baseline checkout. Leave the planner patch out of the run. Exclude windows with drops or skipped summaries. The comparison unit is the scheduled work in a reporting interval.
