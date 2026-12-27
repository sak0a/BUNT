# Indexed packet CPU experiment

Use Linux x86-64, Python 3.10+ and rustc with edition 2024 support. Run from a checkout of the port, with the original BUNT base locally available to `git show`. Set `P` to the directory containing this file. Pick an idle allowed logical CPU, replacing 4 as needed. Use a fresh path for each run. Allow compilation to finish before starting other CPU work.

```sh
P="$PWD/reports/compact_indexed/cpu"
out=$(mktemp -d)
python3 -B "$P/run.py" "$out/run1" --cpu 4 --blocks 32 --repeat 32 --seed 741703
python3 -B "$P/run.py" "$out/run2" --cpu 4 --blocks 32 --repeat 32 --seed 741704
python3 -B "$P/summarize.py" "$out/run1/samples.csv"
```

The runner checks normalized source hashes for BUNT `703aff49` and upstream #741 at `c11aec23`. It extracts the actual `Stream`, `note`, header writer, packed hook, original macro-generated hooks, chunk handoff, `SPARE`, `drain`, `run_line` and `make` from both versions of `crates/jaxe-gpu/src/list/noted.rs`. It compiles both in a single release-style binary with fat LTO and one code generation unit. `packet.rs` is a template. Inspect `experiment.rs` in the output directory for the assembled Rust source. Do not copy the temporary binaries into the repository.

## Scope and controls

The recorder receives five true 32-bit indexed arguments through a runtime function pointer. Other commands use the actual dispatch, mesh dispatch and graphics constant hooks with synthetic inputs. The harness forces recorded lists and directly selects a hook, replacing the host object, table selection and downstream D3D12 calls. A single thread drains synchronously. Its stub consumes each replayed argument in a rolling digest. The queue notification and mutex operations still occur. Stale job references are discarded after each drain outside the timed interval. No worker overlap, GPU, mesh pairing, indirect calls, command-list lifetimes, title execution, console telemetry or actual workload distribution is modeled.

The untimed pass checks 12 stream lengths × four mixes × three modes. It checks every argument, exact order, signed extremes, logical 512-word boundary crossings, physical record ends, residual flush and replay counts. To check sensitivity, change `words + s.saved_words.get() >= CHUNK` to `words >= CHUNK` in a scratch copy of the assembled source. Separately mask the unpacked signed base with `i32::MAX`. Compile each with `rustc --edition 2024` and run `0 1 1`. Each mutant must fail its assertions. Both failed here. These checks cover isolated packet paths. Test live table selection, pairing, workers and release separately on a supported host.

## Interpretation

- Stock is the original source. Off is the port's plain recorder including saved-word accounting. On is the packed recorder. Each block contains a shuffled set of all four comparisons (including off vs off) across four mixes. Each comparison shuffles its input and chooses ABBA or BAAB. Each of four measured arms gets four warmup streams then 32 timed iterations of the same 4,096-call stream. A block's four arms must replay equal digests. Separate seeds change command streams and order.
- The x86-64 Linux thread clock measures recording and synchronous drain in nanoseconds. The wall column includes both plus clock overhead. Minor clock-read, harness, digest, allocator and branch costs remain. Record and replay medians need not sum to the total median. All runs are retained.
- `summarize.py` averages each arm pair inside the four-position block, then reports median A minus B. Positive means fewer ns for B. Columns `q025` and `q975` are percentiles of 5,000 resampled medians over whole blocks for the same mix and comparison. They describe the sampled cloud run. They do not address correlated platform noise or transfer to a different machine.
- `saved_ns_call` uses all recorded calls as the denominator. `saved_ns_indexed` divides the total paired CPU difference by the number of eligible calls, including any effects on other calls. At low exposure this can magnify noise enormously. It is undefined on the zero-indexed control. Check off/off, zero-indexed, run-to-run and ABBA vs BAAB consistency before interpreting a gain.
- Convert a **hypothesis** at a matched mix to CPU milliseconds using `timed calls × saved_ns_call / 1e6`. Do not sum overlapped CPU and GPU intervals, infer the city's exposure from these artificial mixes, or claim FPS improvement from this model. The fixed byte saving is 16 per eligible indexed packet. The allocator still reserves original chunk capacity.

## Sensitivity check

The longer arms above had highly variable CPU time, including in the identical-code control. For a follow-up, shorten the timed arm to **one** stream, keep four warmup streams, and randomize order and input for each quartet. Reuse the compiled binary unchanged. From the directory containing the first experiment binary run

```sh
taskset -c 4 ./experiment 544 1 741705 > short1.csv
taskset -c 4 ./experiment 544 1 741706 > short2.csv
python3 -B "$P/summarize.py" short1.csv
python3 -B "$P/summarize.py" short2.csv
python3 -B "$P/order.py" short1.csv
```

With a single repeat, the summary takes medians of 17 consecutive randomized quartets per case. It then uses those 32 groups for medians, interval estimates and sign counts. Per-arm, paired, and relative summaries are reduced separately. Each group samples different command streams. No slow quartets are discarded. The `order.py` cross-check separates ABBA and BAAB using all raw paired quartets. A significant isolated phase is insufficient for promotion. Check the direction of the total in both runs and in both orders, and compare with A/A and stock.
