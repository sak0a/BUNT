# Measuring RDNA 4 rendering and streaming

Two switches default to on for RDNA 4 adapters and off elsewhere. Set them in the engine environment before starting Jaxe. Use `0` to disable or `1` to enable. Restart between runs.

An RX 9000 also runs eleven programs in a shorter form: [Shaders measured on an RX 9000](measured-shaders.md).

| Switch | Work avoided | Conditions |
| --- | --- | --- |
| `JAXE_SKIP_EMPTY_LISTS` | Submitting a closed title command list with no work | Keeps internal lists, barriers, waits, repeats, deferred work, HUD copies and value writes. Default sampled GPU timing retains lists with recorded timestamps. Full GPU timing, DRED, PIX GPU capture, Tracy and diagnostics builds disable skipping. The allocator debug line reports empty lists skipped per frame. |
| `JAXE_FSR_BATCH_BARRIERS` | Separate barrier groups for independent FSR textures | Uses the same title layout tracking in both directions. Repeated resources, moved depth twins, pooled aliases and unrecognized states retain individual transitions. |

Other changes apply across adapters. Ray tracing reads whole descriptors, retains shared buffers once and reuses table uploads within a batch while the live snapshot is identical. The mip cache keeps up to 128 successful placements per calling thread and compares the full description, subresource and offset. The decoded storage cache reserves a pending key before copying bytes for its writer. Each destination still receives its own data.

## Mesh programs that write each output once

`JAXE_MESH_ONCE=1`, off by default and for Radeon cards only. A translated mesh program first writes its triangles as culled and writes them again where the title's program exports them. AMD's compiler is said to keep all outputs of a group in group memory then, and to copy them out when its lanes are done (Heatwave, on an RX 6650 XT). With the switch each vertex and triangle is written in one place, at the end, and no more of them are declared than there are lanes. The triangles, their order and their values stay the same. Whether it makes an RX 9000 faster is not measured.

- With the switch every mesh program of a Radeon has another key, so **its mesh shaders and their pipelines are prepared again once**. Without it every key stays as it was.
- The log says how many programs are written so, and names each that stays as it was because this could not be shown to give the same.

### Their own counts

`JAXE_MESH_ONCE=counts` or `counts-first` does the same and also names how many vertices and triangles the group really has, where today it is the most the program could have, 128 of each as a rule. The console's first lane asks for that number. Here every lane works it out from the same values. `JAXE_MESH_COUNTS=exact` hands it round through group memory, with a barrier. This needs neither. A program for which it cannot be shown that all lanes of a group get the same number keeps the most.

| Value | Where the counts are named |
| --- | --- |
| `counts` | At the end, just ahead of the outputs, as the console does |
| `counts-first` | As soon as all lanes know them. AMD advises to ask early, as making room takes time |

**Whether it is faster is not measured.** What speaks against it: AMD sets room for places and triangles aside by the declared most, before a group starts, and says that culled triangles cost little. On an RX 9060 XT three of four programs written by hand were slower when they counted first (`akswfwq`, Vodka Continued #766). So there is a measurement without the game, which needs no shaders prepared. It takes about two minutes and ends with a line that says whether a lap is worth it:

```powershell
.\tools\lap\mesh-counts\run.ps1    # in an x64 Visual Studio developer shell, no game running
```

What the title's own programs give, and four of them as files for the Radeon GPU Analyzer:

```powershell
$env:JAXE_TEST_SHADER_CACHE = '<cache>\created-shaders.bin'; $env:JAXE_TEST_MESH_ONCE_OUT = '<folder>'; $env:JAXE_MESH_WAVE32 = '1'
cargo test -p jaxe-shader --lib the_titles_mesh_programs -- --ignored --nocapture --test-threads=1
```

## Pieces that stand in both arms of a branch

`JAXE_ARMS_ONCE=1`, off by default, for every card. Where the game's code says "if this or that, then", the console's compiler wrote what follows again for each way to it. Where the lanes of a wave go both ways, the card runs the piece twice, one half of the lanes after the other. With the switch such a piece stands once, behind the arms. What the two were not given alike comes in by a join. Before that, each `else` is put beside its `if` instead of behind it, and a loop is left at once where it was left by way of its end.

- The same operations run on the same values in the same order for each lane. What other lanes can see stays in its arm: barriers, group memory, atomics, buffers that are written and read, `discard`, and reads whose level comes from the neighbouring pixels.
- A hash, or several with commas between (eight digits or more), takes those programs alone: `JAXE_ARMS_ONCE=776d835d,87df9971`. Only the programs it is on for get another key, **so only their shaders are prepared again**. Without the switch every key stays as it was. A program without such a piece stays as it is.
- The log names each program that had some (`JAXE_ARMS_ONCE:`).

**Whether it is faster is not measured.** What the game's own programs have of such pieces is counted in under two minutes, without the game or the card:

```powershell
.\tools\lap\shader-rules\run.ps1
```

Both forms of each such program, for the Radeon GPU Analyzer, and whether they are valid DXIL:

```powershell
$env:JAXE_TEST_SHADER_CACHE = '<cache>\pipelines\created-shaders.bin'; $env:JAXE_TEST_ARMS_ONCE_OUT = '<folder>'
$env:JAXE_SHADER_OPT = '16716287'; $env:JAXE_UNIFORM_LOADS = '1'; $env:JAXE_JOIN_EDGES = '1'
cargo test --release -p jaxe-shader --lib the_titles_programs_are_valid -- --ignored --nocapture
```

## Views handed over

`JAXE_DIRECT_VIEWS`, off by default, for every card. A shader of the game finds a texture or a buffer in two steps today: a list of ours says where in the card's table it is, and then it is read from there. A buffer asks two more questions. With the switch the engine answers all of that when it binds the shader and puts the answers side by side in a few rows of constants. What the shader reads is the same view and the same bytes. Entries the game picks by a number of its own are still looked up.

| Value | |
|---|---|
| `1` | 17 shaders: the dearest of a frame on an RX 9070 XT at 2560x1440 that run the game's own code, from 0.1 ms |
| hashes with commas between, eight digits or more | those |
| `all` | every shader the game's code is used for |

Only the shaders it is on for get another key, **so only they are prepared again**. Without the switch nothing changes, no key and no bind.

**Whether it is faster is not measured, and it can be slower.** The answers are there at once, so the card's compiler may fetch more views ahead and hold them longer. Where it has no registers left for them it moves them out of the way and back, which costs time. In two of three shaders made up like the game's Mesa's compiler did that, and expects one of them to take 16 % longer. So look at each shader first:

```powershell
.\tools\lap\shader-rules\run.ps1 -Views
```

This counts, without the game or the card, what is gone from each shader, and writes the dearest in both forms (`-lists` and `-handed`) into `target\direct-views` with their root signatures for the Radeon GPU Analyzer. Keep those that need no more vector registers and spill no more scalar ones. Then a lap with `JAXE_CARD_TIMES=1`, A B B A, `JAXE_DIRECT_VIEWS=` and the hashes that are left.

## Device checks

Run these in a fresh PowerShell session with GPU capture and tracing off. The first test verifies fence advancement when every list is omitted, then checks a real barrier and list reset. The second compares cached and direct D3D12 placements. The last times synchronous submissions with 192 empty lists and one barrier. It includes a fence wait. The timings apply only to these operations.

```powershell
$env:JAXE_SKIP_EMPTY_LISTS = '1'
foreach ($fold in '0','1') {
    $env:JAXE_FOLD_BARRIER_LISTS = $fold
    cargo test -p jaxe-gpu --lib empty_title_submission_on_device -- --ignored
}
$env:JAXE_FOLD_BARRIER_LISTS = '0'
cargo test -p jaxe-gpu --lib --release cached_mip_placements_match_d3d12 -- --ignored --nocapture
foreach ($skip in '0','1','1','0') {
    $env:JAXE_SKIP_EMPTY_LISTS = $skip
    cargo test -p jaxe-gpu --lib --release time_empty_title_batch_on_device -- --ignored --nocapture
}
```

## In-game comparison

1. Compare the base commit and PR with the same release build options (`--features bench`), driver, save, lighting, texture budget and RT settings. Enable `JAXE_PERF_LOG=1`. Warm the pipeline cache. Use FSR Quality with frame generation off and no cap.
2. Compare each switch individually in off, on, on, off order. Keep barrier folding fixed. Mark a dense camera turn and a two-minute drive with Ctrl+F3. Compare median frame time and p99 from each run's `present_us` samples. Record stalls above 50 and 100 ms, GPU memory, dropped draws and texture arrival. Keep cold and warm storage runs separate.
3. Check shadows, moving geometry, depth edges, exposure and history resets after resizing. Repeat with frame generation on and check HUD placement. Treat missing draws, late textures, flicker or device removal as regressions regardless of timing.
