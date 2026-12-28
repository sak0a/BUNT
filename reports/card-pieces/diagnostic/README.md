# Screen duplicate card work on the unmodified schedule

Apply [screen.patch](screen.patch) alone to a disposable clean checkout at [703aff49](https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L11743-L11901). Never stack it with one-piece.patch. Only the bench build adds observation. It scans immutable planned ranges once at the end of card_before, uses one nonblocking accumulator per process and emits aggregate counts at the existing performance interval. No addresses, owner IDs, settings, bindings, submissions or ticket changes. A pass through the ranges while the original locks are held can perturb CPU timing. Keep these runs out of scored comparisons.

## Offline checks

From this directory on Linux with Git, Python 3 and Rust 1.98.1, point checkout at clean baseline sources and proposal at the directory containing one-piece.patch.

```sh
python3 -B verify.py "$checkout" "$proposal"
bash cross.sh "$checkout" "$new_external_directory"
```

The first command patches separate temporary copies, checks the host additions, extracts both Rust algorithms and replaces the logging sink. A reference-counted integer represents an owner. Both algorithms receive the same synthetic input, with the candidate's initial group counts available only to the planner. Eight fixtures and 10,000 seeded schedules passed, including adjacent pieces, aliases, owners, skew, partial plans and the dispatch limit. The check also exercises contention and reset. The second command needs cached locked dependencies and the x86_64-pc-windows-msvc Rust target. It archives HEAD to a new directory, checks input hashes, bypasses native D3D12MA and SEH and uses pure Rust BLAKE3. The GPU crate and tests passed Rust type checking for bench. Neither check links or runs Windows code.

## Future unscored screen

In a fresh Windows baseline worktree, use git apply --check then git apply with the absolute path to screen.patch. Build with `cargo build --locked --release -p jaxe --features bench`. Run the usual warm native city route with info logging. Use a session with `JAXE_GPU_TIMING` absent, since [even setting it to zero disables late flights](https://github.com/sak0a/BUNT/blob/703aff4925589195a9a1145e29b9709be2002028/crates/jaxe-gpu/src/host.rs#L5994-L5997). Capture only complete steady intervals containing “card piece screen”. No output or zero denominators mean missing evidence. Reject windows with dropped plans or skipped summaries. Record no_work separately for submissions with work but no card workspace. Idle calls bypass observation.

Sum counts before dividing. Windows are process-wide submission samples, so frames describe a reporting interval and cannot assign work to a specific frame or shader.

- plans = empty + partial + unavailable + eligible. Empty plans have no ranges. Partial means at least one uncompared range, including fully uncompared plans. Unavailable means fully compared but no complete in-flight fetch. Only the remaining eligible plans can benefit.
- ranges and pieces cover all sampled plans. compared_dispatches and compared_groups count planned compare calls and 64 KiB piece occurrences, even on excluded plans. eligible_dispatches and eligible_groups restrict those totals to eligible plans.
- duplicate_groups / compared_groups estimates the share of all scheduled compare groups removed. joined_dispatches / compared_dispatches estimates the share of compare calls avoided. Divide by the corresponding eligible totals for within-path rates. Adjacent runs can save calls without saving groups. with_alias and with_join count affected plans.
- These are schedule counts for a single compare pass. They do not measure changed pieces, fetch bytes, actual command execution, GPU time or FPS. In particular the fetch pass can skip data and clamps dispatch width. Avoid adding both passes together. A negligible share on both metrics argues for shelving the candidate. A repeatable material share warrants separate correctness tests before considering a clean uninstrumented A/B.
