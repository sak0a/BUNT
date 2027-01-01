**BUNT has been public since 31 December 2026.** It was measured on one PC only, with a Radeon RX 9070 XT. Expect bugs, and [report them](https://github.com/sak0a/BUNT/issues).

**New since 2026.12.31.5:** fewer stutters while driving, more frames at 4K output and safer saves. No shaders are prepared again.

- **Please update if you keep folders of your own among your saves.** The game took a folder such as `Backup` beside the save folders in `%LOCALAPPDATA%\jaxe\data` for a very old save and deleted it with everything in it at the next start. The game's own saves were not affected. Such folders are left alone now. A safe place for copies is outside of `%LOCALAPPDATA%\jaxe`.
- **Saves are safer.** The save before is deleted only when the new one is complete. If another program, such as a virus scanner, took a file of the new save at the wrong moment, the whole save could be lost before.
- **Fewer stutters while driving.** The game often waited for the graphics card to copy a small texture back, up to 18 ms at a time. BUNT now keeps those bytes in memory, 32 MB at the most. On the PC below, at 2560 × 1440 by day, this version against 2026.12.31.5, two laps each: frames over 25 ms went from 122 and 100 to **50 and 57**, frames over 30 ms from 38 and 34 to **3 and 5**. The average stayed the same, 57.2 and 57.3 against 57.5 and 57.4 FPS. `JAXE_PLACED_ROWS=0` in Advanced switches goes back.
- **Radeon: the first session after installing is as fast as the later ones.** It ran with detailed crash notes, which made each frame take 12.5 % longer on the PC below: 48 instead of 54 FPS at 4K output. Both launchers turned them on by themselves, as in Jaxe. *Crash data* turns them on when you need them.
- **More frames at 4K output.** With *Quality* upscaling from 2560 × 1440 to 3840 × 2160 that PC went from 50.0 and 50.3 to **54.1 and 54.2 FPS**. Other output sizes run as before. `JAXE_SPLIT_UNREAD=1` goes back.
- **The game's vignette is on for new installations.** It is more than dark corners: by day the sky is brighter with it and the ground darker, at night the sky is darker, as on the console. If you have saved settings, they stay as they are. To see it, turn on *Vignette*.
- **Photo Mode can save its pictures now,** as PNG files in the folder of your screenshots. Before, the game was always told that it cannot. Nobody has tried this in the game yet, so tell us if it fails.
- **A stutter no longer swallows your mouse movement.**
- **After the graphics card stopped responding,** the next Play asks once whether to start with 30 FPS and without the trials you turned on. Your settings stay. It was tested with recorded logs, not with a real hang. `JAXE_GPU_RECOVERY=0` turns the question off.
- **If Windows blocks BUNT** (Smart App Control), the launcher now says so and names the file where it can.
- **A report no longer ends the game.** When the game stood still for 20 seconds BUNT writes down why, and that could close a game that would have come back.
- **The Fluxer button is back** in the launcher. Problems still go to [BUNT's issues](https://github.com/sak0a/BUNT/issues).
- **GeForce and Arc:** rays that the game sets up before the first geometry is ready are no longer lost. No such card has tried it. `JAXE_RT_BUILD_ORDER=0` goes back.
- **`jaxe.exe` started without the launcher** begins with the launcher's settings now. Benchmarks started that way do not compare with earlier ones.
- **Off, for trying:** `JAXE_RT_COMPACT=1` made ray tracing take 265 and 351 MiB less video memory in two pairs of laps on that PC, at the same speed. No NVIDIA card has tried it, and in other builds earlier forms of it made an RX 9000 and an RTX 50 stop.

BUNT is a Windows build of [Jaxe](https://github.com/JaxeMaster/Jaxe) for AMD Radeon cards, with fixes and settings of its own. You need your own copy of the game.

## Install

1. Download **BUNT-Setup-v{version}.exe**. It has everything. The ZIPs are for portable installs and automatic updates.
2. BUNT is not signed, so Windows SmartScreen can warn about it. Compare the file with `SHA256SUMS.txt` before you open it, and leave your protection on. You can also check it on [VirusTotal](https://www.virustotal.com/gui/home/upload).
3. Choose a new, empty folder, never the one of Jaxe. Open **BUNT** and pick your game folder.
4. Press **Play**. The first start prepares all shaders, also if you had Jaxe before. That took about 14 minutes on the PC below. Let it finish.

[What you need](https://github.com/sak0a/BUNT#what-you-need) and [how the first start goes](https://github.com/sak0a/BUNT#first-start) are in the guide. If a file goes missing later, run the same Setup again to repair BUNT.

## What is in it

- Nearly everything in Jaxe up to 30 December. What Jaxe turned on without a measurement stays off here until it is measured. You can turn it on.
- Three causes of stalls while driving were found and removed. One of them needs a PC with more than 24 GB of memory.
- Fixes for 14 places where the game itself can crash or hang, and for flicker near the camera, shadows and light. The game fixes only work with game version 1.0.2.1.
- Story saves imported from a PS5 appear only once they are written completely, and values the engine sets for a moment no longer end up in your settings.
- A new launcher window with a glass look, 10 photo backgrounds, layouts for the Play page and a history of your benchmarks. **BUNT Classic.cmd** opens the earlier window.
- The log notes each freeze, with its cause where it is known. BUNT sends no reports by itself.

## Measured against Jaxe

With [VIrage](https://github.com/VIrage-bench/VIrage) v1.1.1, a benchmark that is neither ours nor Jaxe's: a fixed route of seven passes in ten minutes, by day and by night. Two runs of each, all passes valid. This version was measured on 1 January 2027, the other two on 31 December 2026. The engine of 2026.12.31.4 and .5 is built from the same source as that of .3.

One PC: Radeon RX 9070 XT, Ryzen 7 9800X3D, 1920 × 1080 at native scale, ray tracing on, no frame generation, the same settings in all, fog at 75 % and no vignette.

| Whole route, average of two runs | This version | BUNT 2026.12.31.3 | Jaxe v2026.12.30.1 |
|---|---:|---:|---:|
| Frames over 25 ms in a run | **19.5** | 76 | 353 |
| 99.9 % of the frames are faster than | **23.6 ms** | 27.4 ms | 31.1 ms |
| 99 % of the frames are faster than | **20.6 ms** | 20.8 ms | 24.7 ms |
| Frames per second | 66.6 | **66.8** | 64.0 |

**One PC and a few runs are no promise for yours.** Other cards were not measured, and Jaxe has released newer versions since. [Each pass and the exact conditions](https://github.com/sak0a/BUNT#measured-against-jaxe-on-one-pc) are in the guide.

## Known problems

- **Short hitches remain.** On that route BUNT has some 20 frames over 25 ms in ten minutes, nearly all of them at 150 and 220 km/h.
- **More video memory than Jaxe,** 0.6 to 0.8 GiB on that PC. Nobody has tried a card with 8 GB yet.
- **It needs disk space.** Decoded game data stays on the drive with your user folder: 9 GB on that PC. It can grow to 264 GiB and stops when 4 GiB are free. The guide says how to move or limit it.
- **RX 400, RX 500, RX 5000 and older** prepare all shaders again after most updates. Newer cards mostly keep theirs.

## Going back to Jaxe

Close BUNT and start Jaxe from its own folder. Both use the same saves and in-game settings, so copy `%LOCALAPPDATA%\jaxe\data` to a safe place first. Jaxe may prepare shaders again.

## Reporting a problem

1. Press **Ctrl+F1** when it happens. For stutters also take **Shift+2** with the full F1 panel.
2. **Support & Updates → Save Logs** puts a ZIP on your desktop. Look through it for private things. **Copy Launch Info** on the Play page gives your settings.
3. Send both with your card, driver, memory and what you did to [BUNT's issues](https://github.com/sak0a/BUNT/issues), not to Jaxe.

Credits and licences are in `CREDITS.md` and `licenses` in the package. The source of this version is [the commit it was built from](https://github.com/sak0a/BUNT/tree/{commit}).
