# Shader build safeguards and progress

The launcher and worker selection rules stay unchanged. On a PC with 24 logical processors and a Radeon GPU, Auto starts 8 workers, Max starts 24, Fewer starts 12 and Few starts 6. The original upper limit of 32 still applies to Max and numeric requests. The launcher passes the same presets to the engine as before.

## Driver and memory safeguards

The AMD Auto limit used to apply only to the default worker pool. A manual setting could allow many more pipeline builds into the driver at once. The main pipeline path now has a shared limit of eight concurrent AMD calls for root signature creation, cached pipeline loads and fresh pipeline creation. Workers can still translate shaders and look up cache entries while another thread waits for driver capacity.

The translation and driver stages separately check available physical memory and Windows commit headroom. The scheduler budgets about 512 MiB per active job above a 2 GiB reserve and keeps at least one slot open. This is a scheduling heuristic. It cannot reserve memory, limit an individual allocation or recover a removed GPU.

A rejected cache entry can still be rebuilt. A trapped native compiler fault, a lost device or an out-of-memory error stops an immediate retry. A device error alone cannot identify its cause. Driver-internal threads and unrelated GPU operations are outside the scope of this limit.

## More workers while nobody plays

`JAXE_PRELOAD_THREADS` is one number for everything. The launcher's processor profile keeps it small so that play has its processors: 5 workers on a Ryzen with 16 threads, 4 with 12 and 2 with 8. `JAXE_PRELOAD_THREADS_HELD` adds workers for the time in which nobody plays: the whole of **Compile Shaders**, the menu until it takes input, and the loading screen while it waits for pipelines. After that the additional ones finish what they have begun and rest.

- `auto` leaves two logical processors free. That is 14, 10 and 6 workers on the three PCs above. It stops at 16, with 24 GB of memory at 12, with 16 GB at 8 and with 12 GB at 4. A number asks for that many. There are never fewer than in play. Unset, nothing changes.
- The limits on driver calls stay: eight at once on an AMD card, and by the free memory on every card. With `auto` a Radeon PC with 16 threads therefore goes from 5 to 8 pipelines at once. The other workers translate and fill each turn that comes free.
- The launchers send `auto` for **Compile Shaders** as long as **Shader build threads** is on **Auto** and no Advanced switch names a number of workers. Play sends nothing yet. To try it there, set `JAXE_PRELOAD_THREADS_HELD=auto` in Advanced switches.

## Reading progress

The console and overlay show the list discovery phase, then separate counts for shader translation and pipeline creation. These stages can overlap. A row counts completed jobs, including intentional skips. It can advance quickly when many jobs are cache hits.

The ETA belongs to the stage beside it. The estimator checks the last eight seconds of completions against the average for the whole stage. It withholds long forecasts at startup and hides unreliable estimates during stalls, rate changes, mixed graphics and compute work, and the final batch of jobs.

Offline Compile Shaders also reports pending cache writes. The final time includes those writes. Detected fatal driver errors, failed or stalled cache writes and list startup failures return an error to the launcher. Exit code 3 still means there were no pipeline jobs to process.

## Checking a run

Search for `host pipeline workers: started` to see the actual pool size. Search for `pipeline compiler concurrency changed` and `stage="driver"` to see the admission limit. That figure is a ceiling. It does not measure actual driver occupancy or prove that a crash was prevented.

Run `cargo test --locked -p jaxe-gpu --lib` and `powershell.exe -NoProfile -File tools/test_shader_workers.ps1`. For an offline comparison, use separate cache directories with copies of the same recorded creation lists. Check the started count, driver limit, final job count, pending writes and process exit code. Repeat with the warmed cache.
