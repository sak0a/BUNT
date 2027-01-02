**BUNT has been public since 31 December 2026.** It was measured on one PC only, with a Radeon RX 9070 XT. Expect bugs, and [report them](https://github.com/sak0a/BUNT/issues).

**New: everything is called BUNT now.** Files, folders and switches had Jaxe’s name until now. Update as always with **Check Updates**. Your settings, saved setups, controls, mods and saves come along by themselves.

- **On a Radeon the next start is a long one, once.** The game’s program is `bin\bunt-engine.exe` now and no longer `jaxe.exe`. AMD’s driver keeps prepared shaders by the name of the program and begins anew. On the PC below a first start takes about 14 minutes. Let it finish. After that it is as fast as before.
- **What you set for `jaxe.exe` in other programs has to be set for `bunt-engine.exe`:** a game profile in AMD Software or the NVIDIA app, the graphics card in Windows’ Graphics settings, OBS, RivaTuner, CapFrameX and a firewall rule of your own. On an NVIDIA card set **Fixes → NVIDIA shader heap** again if you had it.
- **BUNT has a folder of its own for saves, `%LOCALAPPDATA%\BUNT`.** It copies your saves there and leaves those in Jaxe’s folder as they are. From then on the two no longer share them. Play says so if you played on in Jaxe, and takes those over if you want. The cache moves without a copy. If you still use Jaxe, BUNT asks first.
- **Old names go on working:** `JAXE_…` in Advanced switches and in scripts, `.jaxeprofile` and `.jaxeshaders` files, and setups from friends.
- **Mods** from the page **Mods** work as before. Mods with an installer of their own, such as those of VISE and ViceNet, may look for `jaxe.exe` and not find the game. Use the page **Mods**, or put their files into `mods` by hand.
- **Back to an older version:** **Switch Version** takes your settings and setups along. The older version uses the saves in Jaxe’s folder again, without what you played since, and prepares its shaders again.
- **Uninstalling:** the uninstaller is still that of the version whose Setup you ran. It leaves newer files behind, beside your settings and mods. If you do not want those back, delete the folder by hand. Your saves are not in it.

[All of it with a table](https://github.com/sak0a/BUNT#everything-is-called-bunt) is in the guide.

**New since 2027.01.02.1: one Quality for the picture.** Nothing in the engine has changed, and on Auto the game starts with exactly the same settings as before, so no shaders have to be prepared again. Your settings and saves stay.

- **Low, Medium, High and Ultra,** on Play and on Graphics in BUNT.exe and as a row in the Classic launcher. With the same console picked, a level sets the same on every graphics card, so you can compare with friends. PS5 Pro has ray-traced sun shadows on High by itself, on every level. BUNT still tunes for your card by itself. Resolution, upscaler, frame rate and frame generation stay as you have them.
- **After the update Quality stands at Auto:** BUNT picks for your PC exactly as before. Your own changes, saved setups and a graphics card you picked yourself are kept.
- **See what you have.** "High, everything set" means that the level is complete, and on Ultra all rows are at their best. The bars show what could go higher. A setting you change counts as your own, and **Back to High** takes it back.
- **High** has in every setting at least the value of the Xbox Series X. **Ultra** sets each as high as it helps the picture. Two stay lower on purpose, and the launcher says why: 16x filtering on all textures looked the same and costs frames, and ray-traced sun shadows at High lose the shadow in hair. On the PC below at 2560 × 1440 and native scale, one start each at the same spot: Auto 59, High 58 and **Ultra 54 FPS**. Both can cost frames and video memory: on a card with little memory stay on Auto.
- **Graphics, Detail and Frame generation are one page now.** The game folder and **Detect best settings** are under **System**. The search finds every setting. The Classic launcher keeps its pages.
- A level counts from the next start of the game.

**If you come from 2027.01.01.1 or older,** this is new for you as well:

- **Light no longer goes out for a moment.** Under roofs, in doorways and on dark car doors, light that comes from other surfaces could go nearly black and come back within a second. BUNT had left out some waits between two steps on the graphics card that are needed after all. On the PC below, watching one roof for two minutes at a time, the light went out in 8 of 9 starts; without that shortcut it did in **none of 6**. The waits cost no frames that we could measure. With the finished fix it stayed on in 8 of 8 starts, though the old engine failed in only 1 of 6 that evening. Every BUNT before 2027.01.02.1 has the fault.
- **More frames at native 1440p on an RX 9000.** Eleven of the game's programs run there in a shorter form. In pictures of 16 views, by day, by night and in rain, we saw no difference. On one drive of our own at 2560 × 1440 and native scale, two laps each, that PC went from 58.6 and 58.8 FPS with 2027.01.01.1 to **60.8 and 60.9 FPS** with 2027.01.02.1, whose engine this version has. That is the average, not a steady 60: one frame in twenty still takes 19.7 ms or more. Both were built for measuring from the sources of the two versions. Other cards keep what they had. [What they are, and how to turn them off](https://github.com/sak0a/BUNT/blob/main/docs/measured-shaders.md).
- **0.6 to 0.8 GB less video memory on a Radeon with 16 GB or more.** On that PC the peak of the same drive went from 10.0 to **9.2 GB** at 1440p and from 9.1 to **8.5 GB** at 1080p. Smaller cards had this already. `BUNT_ALIAS_SHARE=0` in Advanced switches goes back, if you ever see coloured blocks. In more than 700 pictures taken while aiming on that PC there was none. A rifle scope was not tried.
- **The limits for loading, pause and background work now.** They did nothing before. Without a frame rate limit the menu and the loading screens drew up to 1,000 pictures a second. On that PC the game is in the world after **22.4 seconds instead of 27.1** without a limit. With a limit of 60 it was that fast before. Behind another window the game runs at 30 FPS now; a saved 15 becomes 30 once. If your game window never has the focus, for example on a second screen or while streaming, set *Frame rate in background* to **Off** for full speed.
- **Screens that are not 16:9** show the picture in the middle with black beside it, and where the window covers the screen it is no longer scaled twice. Some modes still scale it: a smaller window, *No Signal fix* and some kinds of frame generation. The pointer on the map is where your mouse is now. It sat up to 49 lines too high before. Print Screen no longer squeezes such a picture.
- **Three more guards against crashes of the game itself:** after a teleport out of a fight, near traffic after a teleport, and when a script stops a vehicle. They were tested on rebuilt code only, as nobody here could make the game crash there, and need game version 1.0.2.1. `BUNT_RARE_FAULT_GUARD=0` turns them off.
- **"Feng Shui" and a hard disk.** In other builds the game often closes at *New Game* on the console in that mission, and wherever players named their drive it was a hard disk. If it happens to you, the crash log now says so. Copy the game to an SSD, or move only its folder `pack\shared_minigame000` there and [link it back](https://github.com/sak0a/BUNT#troubleshooting).
- **Compile Shaders finds what AMD's driver has lost.** After a new driver or a cleared shader cache, Play asks once whether to prepare the shaders again. On that PC 2,305 of 88,614 were missing and could have been compiled while playing.
- **DualSense:** lighting, triggers, haptics, gyro aiming with L2 and gestures on the touchpad have a page of their own in both launchers. Gyro, gestures and sound over Bluetooth are off until you turn them on. We could not try every pad and cable, so tell us how yours does.
- **Send Feedback in BUNT.exe** sends a report to BUNT's private channel, if you want it to. Names, PC names and network addresses are taken out first. The launcher asks before it sends a crash report.
- **Saves, sound and storage:** if the graphics card stops responding, BUNT waits up to two seconds for a save that is being written, a damaged piece of game data is read again instead of ending the game, and sounds keep their order.
- **A saved `BUNT_SUBRENDER_ORDER=1`** now acts on every processor. It is no harmless trial: the game can stand still for good. Take it out if you set it once.

BUNT is a Windows build of [Jaxe](https://github.com/JaxeMaster/Jaxe) for AMD Radeon cards, with fixes and settings of its own. You need your own copy of the game.

## Install

1. Download **BUNT-Setup-v{version}.exe**. It has everything. The ZIPs are for portable installs and automatic updates.
2. BUNT is not signed, so Windows SmartScreen can warn about it. Compare the file with `SHA256SUMS.txt` before you open it, and leave your protection on. You can also check it on [VirusTotal](https://www.virustotal.com/gui/home/upload).
3. Choose a new, empty folder, never the one of Jaxe. Open **BUNT** and pick your game folder.
4. Press **Play**. The first start prepares all shaders, also if you had Jaxe before. That took about 14 minutes on the PC below. Let it finish.

[What you need](https://github.com/sak0a/BUNT#what-you-need) and [how the first start goes](https://github.com/sak0a/BUNT#first-start) are in the guide. If a file goes missing later, run the same Setup again to repair BUNT.

## What is in it

- Nearly everything in Jaxe up to 1 January 2027 (`2e3feb74`). What Jaxe turned on without a measurement stays off here until it is measured. You can turn it on.
- Three causes of stalls while driving were found and removed. One of them needs a PC with more than 24 GB of memory.
- Fixes for 17 places where the game itself can crash or hang, and for flicker near the camera, shadows and light. The game fixes only work with game version 1.0.2.1.
- Story saves imported from a PS5 appear only once they are written completely, and values the engine sets for a moment no longer end up in your settings.
- A new launcher window with a glass look, 10 photo backgrounds, layouts for the Play page and a history of your benchmarks.
- The log notes each freeze, with its cause where it is known. BUNT sends no report without asking you.

## Measured against Jaxe

With [VIrage](https://github.com/VIrage-bench/VIrage) v1.1.1, a benchmark that is neither ours nor Jaxe's: a fixed route of seven passes in ten minutes, by day and by night. Two runs of each, all passes valid. 2027.01.01.1 was measured on 1 January 2027, the other two on 31 December 2026. This version has not run VIrage yet. The engine of 2026.12.31.4 and .5 is built from the same source as that of .3.

One PC: Radeon RX 9070 XT, Ryzen 7 9800X3D, 1920 × 1080 at native scale, ray tracing on, no frame generation, the same settings in all, fog at 75 % and no vignette.

| Whole route, average of two runs | BUNT 2027.01.01.1 | BUNT 2026.12.31.3 | Jaxe v2026.12.30.1 |
|---|---:|---:|---:|
| Frames over 25 ms in a run | **19.5** | 76 | 353 |
| 99.9 % of the frames are faster than | **23.6 ms** | 27.4 ms | 31.1 ms |
| 99 % of the frames are faster than | **20.6 ms** | 20.8 ms | 24.7 ms |
| Frames per second | 66.6 | **66.8** | 64.0 |

**One PC and a few runs are no promise for yours.** Other cards were not measured, and Jaxe has released newer versions since. [Each pass and the exact conditions](https://github.com/sak0a/BUNT#measured-against-jaxe-on-one-pc) are in the guide.

## Known problems

- **Changing graphics settings in the F10 menu while playing** can, in rare cases, end the game. Ten players of other builds reported it, none of BUNT. Save before you try several. A fix is being tested.
- **Turning on FSR frame generation for the first time** can stop the picture for some 5 seconds once. Later it takes a tenth of a second.
- **Short hitches remain.** On that route BUNT has some 20 frames over 25 ms in ten minutes, nearly all of them at 150 and 220 km/h.
- **Video memory:** up to 2027.01.01.1 BUNT used 0.6 to 0.8 GiB more than Jaxe on that PC. Since 2027.01.02.1 it takes 0.6 to 0.8 GB less than that one, and the two have not been compared again. Nobody has tried a card with 8 GB yet.
- **It needs disk space.** Decoded game data stays on the drive with your user folder: 9 GB on that PC. It can grow to 264 GiB and stops when 4 GiB are free. The guide says how to move or limit it.
- **RX 400, RX 500, RX 5000 and older** prepare all shaders again after most updates. Newer cards mostly keep theirs.

## Going back to Jaxe

Close BUNT and start Jaxe from its own folder. It goes on with the saves in its own folder, as they were when BUNT copied them. To take newer progress along, use **F10 → Controls → Portable save → Export ZIP** in BUNT and import the ZIP in Jaxe. Jaxe may prepare shaders again.

## Reporting a problem

1. Press **Ctrl+F1** when it happens. For stutters also take **Shift+2** with the full F1 panel.
2. **Support & Updates → Save Logs** puts a ZIP on your desktop. Look through it for private things. **Copy Launch Info** on the Play page gives your settings.
3. Send both with your card, driver, memory and what you did to [BUNT's issues](https://github.com/sak0a/BUNT/issues), not to Jaxe.

Credits and licences are in `CREDITS.md` and `licenses` in the package. The source of this version is [the commit it was built from](https://github.com/sak0a/BUNT/tree/{commit}).
