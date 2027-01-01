# DualSense on Windows

Choose **Auto** or **Controller only** under **Controls**. Steam Controller Support takes priority over native input. If Steam Input or another mapper hides the physical device, disable that mapping for the game.

Open **DualSense** in either launcher. Settings apply at the next launch. **Native input** defaults to **Auto**, so connect the pad first. Choose **On** to start without a pad and plug one in later. This keeps Xbox input available through XInput and skips SDL. Enabling gyro, touchpad gestures or Bluetooth audio also selects native input.

## Controls

- **Adaptive triggers** adjusts weapon resistance and the R2 throttle notch. Off leaves vibration available. **Light bar** follows the game by default.
- **Gyro aim (L2)** defaults to Off. Try **1**, hold L2 on foot and turn the pad. Motion adds to the right stick. Higher values move the view faster.
- **Touchpad** defaults to Off and keeps the normal click. **Map** enables one-finger drag and two-finger pinch on the world map. **On** adds gameplay swipes. **Split** also maps a right-half click to Menu and a left-half click to View.
- Swipes default to their D-pad directions. Choose a different button or Off for each swipe. The game applies your pad layout after the swipe binding.

## Haptics and speaker

USB needs the controller's four-channel audio device enabled in Windows. **Audio haptics** defaults to Auto with **8 dB** gain. The player mixes ordinary rumble into the actuator audio while streaming. Turning audio haptics off also stops the pad speaker. Turn off **Controller speaker** alone to keep audio in the grips. **Extra speaker effects** adds the optional effects bus to the scanner and pad sounds.

**Bluetooth audio** is experimental and defaults to Off. When enabled, the worker sends paired speaker and actuator reports (0x39). With the speaker off, limited report capacity or a failed speaker write, it tries actuator-only reports (0x32). If streaming fails, ordinary vibration resumes and the worker retries. A successful write cannot confirm that a particular controller, firmware or adapter plays the audio.

One pad receives audio at a time. USB takes priority. BUNT uses the controller address to recognize the same pad on both connections. After unplugging, Windows may need time to reconnect the wireless device. Press the PS button if it goes to sleep.

## Hardware checks

1. Start with a wired DualSense or Edge. Check triggers, light bar, scanner audio, ordinary rumble and grip effects together. Toggle the speaker and audio haptics separately.
2. With gyro enabled, hold L2, aim and release. Check for drift at rest and unwanted movement in vehicles and menus.
3. Pan and pinch the map in Auto and Controller only. Close the map, verify each swipe and try both halves of a split click. Check that menu gestures do not fire gameplay buttons.
4. Repeat on Bluetooth with audio off, then on. Plug and unplug USB during play. Check for double input, stuck buttons, lost vibration and repeated sounds. Test after switching focus and after a controller power cycle.
5. Exit while a trigger effect is active and verify the resistance releases. For diagnostics, use `JAXE_HAPTICS_LOG=1` and look for `DualSense actuator stream active` in the log.

## Implementation references

- Darner Native at `ff37fe3` for [Bluetooth audio](https://git.gtahub.st/TrustNo1/Darner/src/commit/ff37fe3ab4c2653c641c1792d7e5d363b0c464c4/native/crates/darner-input/src/haptics/bluetooth.rs) and [Sony motion input](https://git.gtahub.st/TrustNo1/Darner/src/commit/ff37fe3ab4c2653c641c1792d7e5d363b0c464c4/native/crates/darner-input/src/sony_gyro.rs).
- Tequila at `156812b` for [PlayStation reports](https://github.com/recompdev/tequila/blob/156812b6f3e60a0e2d64b6d2520353837cd9ad59/native/crates/tequila-input/src/playstation.rs) and [map input](https://github.com/recompdev/tequila/blob/156812b6f3e60a0e2d64b6d2520353837cd9ad59/native/crates/tequila-input/src/menumouse.rs).
