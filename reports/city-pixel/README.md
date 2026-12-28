# Screen direct and indirect city commands for precomputed pixel offsets

This follow-up to [#71](https://github.com/sak0a/BUNT/pull/71) keeps the original direct cohort and adds a parallel denominator for graphics ExecuteIndirect. The old writer discarded the host verdict even for a selected, bounded program. With a single draw argument and no indirect root writes, the current host can screen the bound PS and packet once per call. The [producer](native/README.md#graphics-executeindirect-extension) records the exact signature kind, record limit and count-buffer flag. No GPU reads are added.

## Reading the indirect report

Use `indirect_minimum_interval_us["25"]` alongside `minimum_interval_us["25"]` and compare the unfiltered counts at `"0"`. Every emitted graphics submission belongs to one denominator. Do not mix timings from separate runs.

| Field | Meaning |
|---|---|
| `groups.submissions` | One interval per completed graphics ExecuteIndirect call, including zero limits. Count and time equal the direct report's `groups.indirect` |
| `groups.count_buffer` and `groups.fixed_count` | Presence or absence of the optional count resource |
| `groups.binding_match` | Nonzero maximum, strict #69 final PS graph, matching mask, eligible guest and host packet. Subgroups break out operation, mask and count source |
| `binding_match_count_pct` and `binding_match_time_pct` | Fraction of submissions and their whole intervals matching the screen. Missing denominator or legacy-only data gives null |
| `groups.unresolved` | Unknown, conflicting or unavailable proof, including legacy rows with no host verdict |
| `executed_draws` and `nonempty_dispatches` | Always null. The arguments and counter reside on the GPU |

An indirect-only origin now passes the completeness check when it has a typed graphics submission. The reader rejects mixing old and new indirect formats, missing typed origins or guards, malformed counts or PS bytes. Historical indirect rows cannot establish coverage. Top-ten PS rankings are independent by submission type. A zero in this report only addresses the narrow #69 screen. The #67 table and fourth-row experiments need their own admission tests.

Run the fixture and both duration oracles below. They cover a counted mesh call whose maximum is 91 but contributes one interval, zero and maximum limits, mixed and indirect-only origins, and preserved direct totals. The separate seeded oracle exercises 35,840 synthetic commands, 256 rankings and 1,024 cohorts. These are arithmetic tests. Windows acceptance, recording overhead and actual city coverage remain open.

## Original direct screen

[Plan](plan.md) · [Final PS screen](static/README.md) · [Native observer](native/README.md) · [Reader](city.py) · [#69](https://github.com/sak0a/BUNT/pull/69)

**No live city percentage is available yet.** The observer is a separate, unscored experiment based on BUNT `baacf406cd04531b47001e67d7bddc84e809f4d5`. The draft adds files under reports only. It never substitutes a program or rewrites a root packet. No game files or captures are included.

## What to report

A shader inventory can answer whether the required operations appear. For an actual draw denominator use the optional second step below. Choose the city segment and thresholds before seeing results. Defaults use 600 m inclusive to 1,200 m exclusive on one validated lap. The primary cohort contains timed direct graphics commands with a measured interval of **at least 25 µs**. Cohorts at 0, 10 and 100 µs show sensitivity. This is a screening threshold chosen for this experiment. It does not define a hitch.

| Result in `minimum_interval_us["25"]` | Interpretation |
|---|---|
| `groups.direct` | All timed native title draw, indexed and mesh calls observed in the selected window above the cutoff, including exclusions |
| `groups.indirect` | Timed indirect calls separate from the direct denominator. No count of GPU-generated records or executed draws is inferred |
| `groups.paired` and `groups.root_pair` | Broad syntax screens for potential related work. They do not reproduce the #67 V1/V2 gates |
| `groups.shape` | One strict graph in the final PS. Other uses of the offset or slot disqualify it. This count can still include the wrong guest width |
| `groups.candidate` | Graph and variant agree, CPU binding and width checks pass for a nonempty direct command, AMD and guest Wave64 checks pass |
| `groups.unresolved` | Unknown pipeline, unsupported listing, variant disagreement or a strict graph with an unavailable snapshot or concurrent sweep |
| `direct_candidate_count_pct` | Candidate commands divided by direct commands in this cohort |
| `direct_candidate_time_pct` | Sum of candidate interval ticks divided by direct interval ticks in this cohort |

Each group includes command count, distinct associated PS digests, total interval ms and ms per retained recording origin. Counts can overlap across tiers. `static_reasons` and `host_verdicts` are separate partitions of direct commands. Inspect `shape_host_*` and `mask_conflict` for attrition after a strict match. No denominator yields JSON null for that fraction. The top-ten table ranks identified PS digests by cumulative direct ticks before applying any threshold, retains positive ties and repeats the funnel inside that set. Many short commands can dominate a route.

Only completed lists observed during the fly contribute. An origin is the frame token sampled when a command was recorded. It can differ from the execution or present frame. The [route hook](route.patch) associates it with the requested camera distance by sampling the same counter after each route update. One token is discarded at each segment boundary. Require a consecutive origin for every interior update, commands on both guards and every retained origin, and at least three later origins before route closure. Lists completed outside the route are unavailable. A repeated list is counted at each observed execution with its original token. No completion or visible-pixel coverage is implied for the whole game.

The command interval extends to the next noted operation or list end, including other shader stages, waits, unmarked commands and overlap. GPU timing serializes lists and changes the schedule. Time covered cannot be interpreted as pixel cost or attainable savings. No diagnostic can establish frame rate. This screen cannot prove a private packet available for replacement, immutable descriptor and backing lifetime through execution, or native visual parity. A recorded match still needs those proofs. `deployable_draws` and `savings_ms` are always unknown.

## Two steps on the private machine

1. **Existing data first.** After the queued benchmarks, use `python -B reports/city-pixel/static/screen.py PRIVATE_PIXEL_DIRECTORY` with DXC available, separately for ordinary and masked PS files from one arm. A zero in a complete final-byte set argues against pursuing this narrow graph. A cache or ordinary pre-replacement save cannot show the actually selected variant, frequency or cost. Never join these files by guest name to a legacy timing summary.
2. **Only if worth a diagnostic.** Use a complete checkout containing this report and its base commit. Use a fresh directory outside any checkout, with a working MSVC toolchain and the repository's normal build prerequisites. The following PowerShell prepares and builds an isolated copy. It does not launch anything.

```powershell
$kit = Join-Path (Get-Location) 'reports/city-pixel'
$work = Join-Path $env:TEMP ('bunt-city-' + [guid]::NewGuid())
$env:JAXE_CITY69 = $work + '-private'
python -B "$kit/prepare.py" (Get-Location).Path $work
if ($LASTEXITCODE) { throw 'Preparation failed' }
Push-Location $work
try {
    cargo build --locked --release -p jaxe --features 'bench,diagnostics,jaxe-hle/city-screen'
    if ($LASTEXITCODE) { throw 'Build failed' }
} finally { Pop-Location }
```

Use a dedicated shell and disposable test installation, no other active session. Use this build and its own replacement shaders and caches. Confirm executable hash, RX 9070 XT, standard AMD profile, native mesh path, native frames, same resolution, speed, route and settings. Keep the existing standard shaders, with extra replacements, probes and overrides off. Require a complete one-lap drive with the normal validated moving camera, no device failure, no dropped draws and clean exit. Retain the drive and viewport checks outside this reader. The switch values below belong only in this diagnostic process. Close its shell before any scored run.

```powershell
$env:JAXE_DRIVE_LAPS = '1'
$env:JAXE_D3D12_DRED = '1'
$env:JAXE_GPU_TIMING = '1'
$env:JAXE_OPT_VIEW_MIRROR = '1'
```

Run the established isolated drive with those settings. After exit and viewport validation, use `python -B "$kit/city.py" "$env:JAXE_CITY69"`. Repeat with `--start-m` and `--end-m` for a prespecified quiet interior control. The output folder must be new at startup. The report reads the raw log twice and checks its digest, every batch footer, row order, frequency, route and each joined direct or typed indirect PS against its exact file. Reject incomplete runs. Keep captures, shader files, identifiers and logs private. Share aggregates only. Unset the diagnostic environment by closing that shell. Return to the original build and its separate caches.

## Reproduce in the cloud

Use the [#69 Linux toolchain](../pixel-root/README.md), Python 3.10+, Git, Rust 1.98.1, DXC/DXV and fresh external scratch. From this checkout run the following. The two native emission probes use distinct build directories.

```sh
kit="$PWD/reports/city-pixel"
out="$(mktemp -d)"
python3 -B reports/pixel-root/emit.py "$PWD" "$out/emit"
python3 -B "$kit/static/check.py" "$out/emit"
python3 -B "$kit/static/native.py" "$PWD" "$out/native"
python3 -B "$kit/static/position.py" "$PWD" "$out/position"
python3 -B "$kit/native/verify.py" "$PWD"
python3 -B "$kit/check.py" "$out/emit"
python3 -B "$kit/weighted.py" "$kit" "$out/emit"
python3 -B "$kit/mixed.py"
bash "$kit/cross.sh" "$PWD" "$out/observer"
```

The Rust writer sent a synthetic route through the real DXC scanner and Python reader. Four of twelve commands cleared the 25 µs screen, covering 100 of 744 µs. This checks arithmetic on invented intervals only. The reader rejected 28 damaged captures. An independent check compared 37,289 seeded commands across 512 windows and 2,048 threshold cohorts to an exact fractional oracle at six clock frequencies. All 512 missing-footer controls failed. [The test](weighted.py) caches three trusted synthetic inputs to isolate the accounting.

## Independent review and decision

- The initial detector assumed position was input zero. A second implementation found both lost matches and an erroneous match when TEXCOORD preceded position. The revised parser uses actual SV_Position metadata and passed the alternate signature controls. Two byte-identical Wave32/Wave64 pairs exposed the need for a separate guest gate.
- The initial host observer did not exclude a pending slot free. It now takes a nonblocking sweep guard, checks current sweep completion and refuses pending changes for the selected slot. Contention, invalid mirrors and concurrent copies remain unresolved. The CPU tests include failed locks, stale binding, pending and unrelated slot changes, and 482,040 arithmetic comparisons. Known unsupported views and zero/CBV markers remain outside the candidate tier.
- Trust the accounting on the supplied fixtures. Native coverage is unknown. A zero with substantial unresolved, indirect or out-of-scope work cannot rule out other routes. If the potential share is material, verify descriptor lifetime, host packing, variant rebinding and visual parity separately before any uninstrumented matched trial. Shelve this exact specialization if genuine complete coverage is negligible. Never apply this observer to a scored binary.

The integrated cross check needs locked dependencies cached locally for the app and both crates. It skips D3D12MA, SEH and the native mimalloc build. The separate Windows instructions keep the normal native builds. Use a disposable external directory for temporary files.
