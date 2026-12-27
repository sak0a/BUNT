# Compact indexed stream correctness check

Use Python 3.10+ and a Rust 2024 compiler on x86-64 Linux. From the directory holding `run.py` and `check.rs.in`, run `python3 -B run.py /absolute/path/to/compact-checkout --mutations`. The script reads source files, compiles in a temporary directory, starts isolated test processes and exits on a failed check. Use a trusted checkout. Recheck the extraction if the production sources change.

## Scope

The test extracts the port's actual flag parser, object and table types, slot remapping, recorded method tables, hooked-list recognition, selected plain and array recorders, compact draw writer and reader, mesh pair extension, chunk queue, replay, drain and submission logic. All dispatches enter through the selected function table. The D3D12 backend is replaced by a typed event sink. The host, tracing, primitive buffer metadata, mesh pairing mode and result, and unused methods are stand-ins. The registration of a live native list and execution of GPU work are outside this test.

Each process constructs older and newer tables. Once all workers are joined the test changes the environment in the same process, then verifies that the once-read switch still has its initial value for the second table. The five initial values are unset, `0`, `true`, `1` and space-padded `1`. Only the last two opt in. Each runs in all three simulated pairing modes. The real pairing path additionally requires the legacy backend. Workers take actual queued chunks on a separate thread and join before the next record. This checks handoff and memory reuse with deterministic ownership. It cannot certify scheduling races.

## Observations

With Rust 1.98.1 on the #741 port, all 15 processes and 30 table runs passed. Across these runs, 493,860 logical calls included 304,560 indexed calls. Equality checks compare the complete ordered sequence, including signed base extremes, high unsigned values, direct mesh calls, copied scissors arrays after source mutation, paired indirect operations, drain visibility and the counters. The stream checks cover null draws, a foreign table, oversized arrays, physical length, alignment, end offsets, virtual length and resets.

* Each table produced 124 handoffs with pairing off. Both simulated pairing modes produced 121 handoffs and 479 successful pair extensions. The observe mode replays the two individual calls while execute mode reaches the simulated paired sink. All cases also had 120 periodic drains.
* In the targeted boundary case, 71 indexed calls and three topology changes reach 506 virtual words. A single eligible mesh adds five. Its paired extension adds one. Compact recording therefore hands off at 370 physical words, exactly the same logical point as the 512-word plain path.
* Five deliberate mutations were rejected. They changed the saved-word increment, omitted its reset, ignored the paired extension's virtual length, lost hook recognition or clamped negative bases to zero.

This is a correctness check. It cannot establish CPU time saved or visual equivalence. A five-word packed record replaces seven physical words, but the queue schedule and initial vector reserve are unchanged. Verify the marked native D3D12 integration test with the actual recording mode active before drawing gameplay conclusions.
