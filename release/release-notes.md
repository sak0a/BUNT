**BUNT has been public since 31 December 2026.** It was measured on one PC only, with a Radeon RX 9070 XT. Expect bugs, and [report them](https://github.com/sak0a/BUNT/issues).

**New since 2026.12.31.4, please update:** *Fix Shaders* and *Shader Cache Folder* touch nothing but a shader cache. Before, a wrong folder typed by hand as `CacheDir` in `jaxe.ini` could be deleted by the second *Fix Shaders*, and BUNT Classic also deleted other folders named `cache-old-…` beside the cache. Who never edited that line and has no such folder was not affected. Old `cache-old-…` folders without a `fix-shaders.txt` in them stay now: delete them yourself if you do not need them. The game runs the same.

**Since 2026.12.31.3:** the new logo in Setup, the desktop shortcut and BUNT Classic.

BUNT is a Windows build of [Jaxe](https://github.com/JaxeMaster/Jaxe) for AMD Radeon cards, with fixes and settings of its own. You need your own copy of the game.

## Install

1. Download **BUNT-Setup-v{version}.exe**. It has everything. The ZIPs are for portable installs and automatic updates.
2. BUNT is not signed, so Windows SmartScreen can warn about it. Compare the file with `SHA256SUMS.txt` before you open it, and leave your protection on. You can also check it on [VirusTotal](https://www.virustotal.com/gui/home/upload).
3. Choose a new, empty folder, never the one of Jaxe. Open **BUNT** and pick your game folder.
4. Press **Play**. The first start prepares all shaders, also if you had Jaxe before. That took about 14 minutes on the PC below. Let it finish.

[What you need](https://github.com/sak0a/BUNT#what-you-need) and [how the first start goes](https://github.com/sak0a/BUNT#first-start) are in the guide. If a file goes missing later, run the same Setup again to repair BUNT.

## What is in it

- Nearly everything in Jaxe up to 30 December. What Jaxe turned on without a measurement stays off here until it is measured. You can turn it on.
- Two causes of stalls while driving were found and removed. The second one needs a PC with more than 24 GB of memory.
- Fixes for 14 places where the game itself can crash or hang, and for flicker near the camera, shadows and light. The game fixes only work with game version 1.0.2.1.
- Story saves imported from a PS5 appear only once they are written completely, and values the engine sets for a moment no longer end up in your settings.
- A new launcher window with a glass look, 12 photo backgrounds, layouts for the Play page and a history of your benchmarks. **BUNT Classic.cmd** opens the earlier window.
- The log notes each freeze, with its cause where it is known. BUNT sends no reports by itself.

## Measured against Jaxe

One PC: Radeon RX 9070 XT, Ryzen 7 9800X3D, 1920 × 1080 without upscaling or frame generation, ray tracing on. The same drive through the city at noon, two laps each, shaders prepared, fog at 75 % in both. Jaxe is its release v2026.12.30.1 as it comes, BUNT a build of 30 December, not this one.

| Average of two laps | BUNT | Jaxe |
|---|---:|---:|
| Frames per second | **67.8** | 65.6 |
| Slowest 1 % of the frames | **41.6 FPS** | 33.2 FPS |
| Frames over 25 ms in a lap | **42** | 322 |
| Longest frame of each lap | **36 and 37 ms** | 47 and 75 ms |
| Video memory at the peak | 9.4 GiB | **8.8 GiB** |

**One PC, one route and four laps: a hint, no proof and no promise for your card.** One shader was not ready in one lap of Jaxe. Other cards were not measured, and both programs have changed since.

## Known problems

- **Short hitches remain.** A lap of almost four minutes has some 25 to 42 frames over 25 ms, mostly at the same places.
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
