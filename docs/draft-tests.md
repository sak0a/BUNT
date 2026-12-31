# Test plan for the drafts #83 to #91 on the PC (RX 9070 XT, 9800X3D, 32 GB)

One build of this branch (never merged) for everything below. Nothing here ran on a card yet.
Marks: **[code]** read or checked here, **[PC]** measured there before, **[guess]**.

## 0. Rules for all tests

- **Build.** `cargo build --locked --release -p jaxe --features bench` (without `bench` there is no performance log) and once `cargo test --locked --release --no-run -p jaxe-gpu --lib`. Start after the VIrage runs, nothing else on the PC.
- **Base (A).** The environment that our launcher sends for this card, frame limits, VSync and `JAXE_LOADING_FPS`, `JAXE_PAUSE_FPS`, `JAXE_BACKGROUND_FPS` at 0, native 1080p, the game's own fog. **Never a bare `jaxe.exe`:** without the launcher's zeros the engine turns its own trials on (`JAXE_SMEM_VEC`, `JAXE_BATCH_SIGNALS`, `JAXE_UPSCALER_BIAS` and more) [code].
- **Against `main` this branch sends two names more, both 0:** `JAXE_DRIVING_TRIALS`, `JAXE_FOCUSED_FLARES`. The other new switches stay unset, which is off. Not off by design: Compile Shaders gets `JAXE_PRELOAD_THREADS_HELD=auto` (#83), and after a hang the launcher asks once (#91) [code].
- **Cache.** One copy of the warm cache per arm. This card's shader keys are those of `main`, so nothing is prepared again [code]. Only test 8 (one road shader) and Focused in test 11 (streaks, ghosts, final picture) need that.
- **Lap.** Built-in drive, one lap a start, game in front. "Usual" is 20 m/s: 229 s, 7.5 minutes with start and settling [PC]. "Fast" is `JAXE_DRIVE_SPEED=60`: 76 s, about 5 minutes [guess]. Any shader miss makes the lap invalid.
- **Block.** A B B A. Two neighbouring blocks with the same A share the lap between them (copy its folder into both). An invalid lap costs its whole block. The scorer takes one name per block (`compare.py <folder> --variable JAXE_...`).
- **One block sorts out, two decide.** One block may drop a draft. "Take it" for a default needs a second block with that switch alone and `TIMING_CLEAR`, or `REVIEW` with each reason explained.
- **"Not worse"** below means: within the scorer's limits (FPS 3 %, p95 8 %, p99 12 %, p99.9 15 %, no freeze of 500 ms) **and** frames over 25 ms not more than 10 a lap above the A laps. Normal here: 70.4 to 70.8 FPS, 24 to 33 frames over 25 ms, 1 % low 42 to 45 [PC].
- **Stop at once** on `device removed`, a hang or a black picture. Keep the log, never repeat that switch the same day.

**Verdicts.** Take it: ready to merge, still off, a default only after the second block. Drop it: close the PR. Unclear: stays a draft.

## 1. Order and time

| # | Test | PRs | Game | Hours |
|---|---|---|---|---:|
| 1 | Checks and measurements | 85 86 89 90 91, first look at 83 84 | no | 0.5, and 0.5 for the builds [guess] |
| 2 | Warm-up and trace lap | 87, decides 88 | 2 laps | 0.25 |
| 3 | Half an hour with one switch | 86 | 8 laps in one start | 0.6 |
| 4 | Memory block | 85 86 | 4 laps | 0.5 |
| 5 | Driving, usual route | 90 | 3 laps | 0.4 |
| 6 | Driving, fast: reads | 90 | 4 laps | 0.35 |
| 7 | Driving, fast: detail | 90 | 3 laps | 0.25 |
| 8 | Sharper textures | in the engine | 5 laps | 0.65 |
| 9 | More shader workers | 83 | no | 0.3 |
| 10 | Four first starts | 84 | yes, by hand | 1.2 |
| 11 | Pictures at night | 89 90 and test 8 | yes, by hand | 0.75 |
| 12 | Nothing on, against `main` | all, before any merge | 8 laps | 1.0, and a second build |

**Tests 1 to 4: 2.4 hours. Tests 1 to 11: 6.3 hours**, 2 of them with somebody at the pad. Second blocks for what survives: 0.5 hours each on the usual route, 0.35 on the fast one, so 1 to 2.5 more. **All of it with test 12: 8.5 to 10 hours.** Test 9 needs no game and can fill any gap.

## 2. The tests

### 1. Without the game
Each GPU test alone: `cargo test --locked --release -p jaxe-gpu --lib -- --ignored --exact --nocapture <name>`

| Name and switch | Take | Drop |
|---|---|---|
| `heaps::copies::tests::what_the_budgets_of_the_lists_take_on_this_card`, `JAXE_LIST_TIGHT=1` | prints `committed: 256 KiB`, or 128 or more | **64 KiB or less: close #85,** leave it out of test 4 |
| `rt::shrink::immutable_build_moves_after_both_lists_retire_and_old_table_keeps_original` | passes | fails: no test 3, #86 stays a draft |
| `barriers::driving_barrier_uses_the_recorded_producer_and_preserves_a_mixed_interval` and `rt::static_reuse::large_mesh_recovers_only_when_enabled_after_completion`, once unset, once `JAXE_DRIVING_TRIALS=all` | pass both times | fails: leave that part out of test 5 |
| `draw::focused_bloom::focused_bloom_tracks_the_slider_and_preserves_the_scene`, `JAXE_FOCUSED_FLARES=1`, `JAXE_SHADER_REPLACE=<target\shader-replace>`, `JAXE_TEST_FINAL_PICTURE=<program 7c649c422f6208e4>` | passes | fails: no Focused in test 11 |

- **#91:** `tools\test_auto_tune.ps1` in Windows PowerShell must print `PASS One calm start after a hang, without the trials, and only then`. In `launcher\src-tauri`: `cargo test --locked --lib calm_start` (3 tests, one of them needs PowerShell). **All pass: take it.** One fails: drop until fixed. No lap needed, the engine gets nothing new.
- **#89:** `tools\test_lens_effects.ps1`. Then `python -B tools\test_optical_shaders.py <folder of the game's shader programs> --exe <jaxe.exe> --replacements <shader-replace>`: `focused` must change exactly the streak and ghost programs, `focused-off` none. The folder needs every program in `docs/lighting/shader-map.csv`. If the PC has none, skip this and the last row above. Test 11 then stands alone.
- **#83:** in the newest `logs\compile\precompile-*.log` of a long pass read `| N workers, driver calls n/8`. N = 5: go on. N = 8 already: there is nothing to win here, drop test 9.
- **#84:** `tools\firststart.ps1 -Cache <cache> -Known crates\jaxe-gpu\src\pipeline\known-drawn.txt` (only reads). Of the pipelines drawn here **80 % or more** known: do test 10. **Under half: drop #84.** Between: only its first pair.

### 2. Trace lap (#87, and whether #88 lives)
One unscored lap (its misses must be 0), then one with `JAXE_FRAME_TRACE=22` and `JAXE_CARD_CLOCK=1`. Not for a score, nothing else set.
`python -B tools\long_frames.py <run folder> --least 25 --waits`

- The lap counts if it has 20 to 35 long frames and is within 1 % of the usual FPS.
- **#87 take:** the lap counts and `frame wait` and `frame path` read without a gap. None of its four names (`geometry_table`, `streamed_memory`, `guards_lock`, `journal_lock`) in 20 long frames is an answer as well: those locks are out. **Drop:** the lap is over 1 % slower twice, or the records break.
- **#88 drop:** `geometry_table` on the way back of two long frames or fewer. **Three or more:** one block with `JAXE_PIECES_APART=1`, right behind test 5 with the same A (3 laps, 0.4 hours). Take: frames over 25 ms a third fewer in both pairs, not worse otherwise. Less than that is unclear, one block cannot show it.
- Name the wait with 20 % of all time over the usual, or with 2 ms and more in 7 frames. The switch that fits it then gets a block of its own: `JAXE_SEND_FIRST=1` (the submitting thread), `JAXE_DSTORAGE_PRIORITY=normal` (the write watch's locks), `JAXE_DSTORAGE_WORKERS=2` (decoding slows everything), `JAXE_HELPER_PRIORITY=above` (the title's fence set late). That may be worth more than all the drafts.

### 3. Half an hour alone (#86)
`JAXE_RT_COMPACT=1`, `JAXE_DRIVE_LAPS=8`, usual route, unattended, before any lap of test 4. An earlier form of this lost an RX 9000 in another port, so no other switch beside it.
- It counts only if `prebuilt structures compacted, since the start` comes and `structures` grows.
- **Drop for RX 9000:** `device removed`, a hang, wrong shadows or reflections. **Go on:** none of it and at least 100 MiB between `before_mib` and `after_mib`. Under 50 MiB: drop. 50 to 100: unclear.
- On the side: `drive_soak.py` on the folder shows memory that grows from lap to lap.

### 4. Memory block (#85 and #86 together)
B: `JAXE_LIST_TIGHT=1` and `JAXE_RT_COMPACT=1`, or the one that is left. **They may share a block:** each has its own place in the line `the layer's memory on the host device`. `compare.py` refuses two names, so use `--inspect` on each lap and `tools\frame_tails.py`.

| | Read, at the largest `used_mb` of `VRAM sample` | Take | Drop | Unclear |
|---|---|---|---|---|
| #85 | `on the card and in no pool`. Also `lists' indirect budgets ... how=Pages` or `Pieces`, and `list_budgets` in `copy slabs` | 60 MiB less or more | under 30 | between |
| #86 | pool `ray tracing`, `buffers_now_mib` | 100 MiB less or more | under 50 | between |

Both only if the block is not worse. If it is worse, a block for each alone (1 hour) before a verdict.

### 5. Driving, usual route (#90: `barriers`, `blas`)
B: `JAXE_DRIVING_TRIALS=barriers,blas`, base `0`, last A of test 4 as first A. **They may share a block:** different counters in `runtime activity`.
- The counters run in A too, so compare the end of the lap. `stage_narrowed` no higher than in A: **drop `barriers`.** `rt_blas_rehydrate` (structures built again) no lower: **drop `blas`.**
- Both act, and FPS, 1 % low and frames over 25 ms differ from A by less than the two A laps from each other: nothing to win on this card, **drop both.**
- **Better** in FPS or frames over 25 ms in both pairs: a block for `barriers` alone. What is left is `blas`.
- **Worse:** the same block. A gain and a loss can hide each other here, so never take a part from the shared block.
- Flicker in water, hair or particles ends `barriers`, whatever the figures say.

### 6. Driving, fast (#90: `reads`)
`JAXE_DRIVE_SPEED=60` in both arms, B `JAXE_DRIVING_TRIALS=reads`. **Alone.** Read frames over 25 ms and `storage waits` (`avg_ms`, `over_100ms`). No counter says that it acted.
- **Take:** a third fewer frames over 25 ms in both pairs, or a quarter less `avg_ms` with no more `over_100ms`, not worse otherwise. **Drop:** neither moves by more than the A laps differ, or `over_100ms` rises. Else unclear.

### 7. Driving, fast (#90: `detail`)
B `detail`, last A of test 6 as first A. **Not with `reads`:** `detail` asks for more to load, `reads` hides what that costs. It does nothing on the usual route (starts above 28 m/s). No line in this build's log says that it acted: `reads` in `storage waits` must be higher than in A.
- **It must not bring the old stalls back.** Drop: more than 10 frames over 25 ms more a lap, `slow submission begin` where A has none, `upload_made` in `heaps made by any thread` rises through the lap, or 300 MiB more memory.
- Not worse: unclear until test 11 shows a sharper road, then take. Only if frames over 25 ms are what fails **and** `reads` passed: three laps with `detail,reads`.

### 8. Sharper textures (no PR, in the engine)
`JAXE_ROAD_GRADIENTS=protected` in **both** arms, A `JAXE_UPSCALER_BIAS=0`, B `1`. Then the scorer has one name, and A looks as today [code]. One unscored lap first for the road shader. Alone, it changes the picture.
- **Limits (my proposal):** at most 1 FPS less, p99 at most 1 ms more, frames over 25 ms not more than 10 a lap above A, at most 300 MiB more memory.
- **Take:** within the limits in both pairs and test 11 shows sharper streets without more shimmer. Then the launchers send 1. The commit is ready (on a branch of its own) and needs a rebase. **Drop:** 2 FPS or more, or visible crawling. Between: the owner decides by the pictures.

### 9. More shader workers (#83)
`tools\firststart.ps1 -Cache <cache> -Bin <folder of jaxe.exe> -Work <empty folder>`. It copies, runs four passes over 12,000 pipelines in the order A B B A and says the verdict. Each pass has a program name of its own, so AMD's driver keeps four small stores more. Leave them.
- **Take:** `CONFIRMED` (15 % or more in both pairs), `AtOnce` near 5 and near 8. **Drop:** `FAULTS`, or under 5 %. **Unclear:** `NOT CONFIRMED` with 5 to 15 %.

### 10. Four first starts (#84)
Order: unset, 1, 1, unset for `JAXE_KNOWN_DRAWN_FIRST`. In all four an **empty** cache folder, a program name of its own, `JAXE_TAKE_LISTS=0`, and `JAXE_PRELOAD_THREADS_HELD=auto` if test 9 took it. The same save, 10 minutes on the same way by hand. Not the built-in drive, it waits for everything.
- Read the last `pipelines first needed in play` (`compiled`, `stood_ms`, `over_100ms`, `at_entry_*`), `those the title is known to draw are made or begun` (`s`, `menu_held`, `in_world`), `startup preparation complete` or `menu input released at wait limit`, `render phase preload wait ended` (`ms`).
- After the first pair: `compiled` and `stood_ms` less than a quarter lower: **drop,** skip the second. **Take:** both halved in both pairs, and neither the menu nor the world comes later. Else unclear.

### 11. Pictures at night (by hand)
Same save, spot, weather and hour, camera still, 60 s each, then slowly moving. Native, change, Native. **One change at a time.** The built-in drive always flies at noon, so night laps as the text of #89 asks for them do not exist.

| Change | Where | Look at |
|---|---|---|
| Lens effects **Focused** (#89) | a lamp in the middle, then at the side, oncoming cars | streaks gone at the side, no coloured ghosts, HUD and scene unchanged. The log has `selected final picture shader` with `focused` in its path and no `bloom variant unavailable`. Card time not above Native by more than two Native runs differ |
| `JAXE_UPSCALER_BIAS=1` with `protected` (8) | concrete under a street lamp, wet asphalt, leaves | sharper, no bands, dark specks or crawling |
| `history` (#90) | the same change of place three times each | less smear in the first second. No difference: drop it |
| `detail` (#90) | a fast street by day | the road sharpens earlier |

**#89:** no fault and the owner likes it: take, as a choice that is off. A fault: drop until fixed. It never becomes a default.

### 12. Nothing on, against `main` (before any merge)
All nine touch the engine or its start, so the merge check wants one comparison with every switch unset: a bench build of `main` (A) and this branch (B), two blocks, `compare.py` without `--variable`. **The only test that one build cannot answer.** `TIMING_CLEAR` clears the usual route of all nine at once, #87's added load included. A `REGRESSION` holds all of them. `main` is d89cff02, whose engine is the one of the released 2026.12.31.3, but that file has no performance log.

## 3. What this card cannot decide
- **`memory` (#90):** needs 6 or 8 GB. A smaller budget by a switch is no substitute.
- **`predict` (#90):** acts only while pipelines are prepared after a session with waits of 8 ms. Drop it from the list or leave it off. Not worth four more first starts.
- **#86** on RTX 50, RX 7000 and RX 6000. **#85** elsewhere (some 45 MB expected, not 190).
- **#83** on 4 and 6 cores, with 16 GB of memory, and on GeForce and Arc, which go to 14 compiles at once.
- **#89** for the old cards that prepare their shaders again (RX 400, 500 and 5000, Vega, GTX 10 and 16).
- **#91 with a real hang:** which code AMD's driver gives. `dxcap.exe -forcetdr` resets the whole driver, so only with the owner's yes and as the very last thing.

## 4. Other drafts, on the side only
- **#9:** in any A lap read `ms taking the lists` in the line `submit ahead`. Under 0.15 ms: close it, less than 0.1 can be saved. More: stays open, needs its own build.
- **#30:** no. This build times neither of its two writes, not in test 10 either.
- **#70:** no. Its counter is not in this build.
- `known-drawn.txt`, `firststart.ps1` and this plan answer nothing about GeForce or Intel cards.
