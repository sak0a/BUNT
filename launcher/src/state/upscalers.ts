/**
 * The upscalers that stand in for FSR, in lower case, and what the player needs for each: a text key. All but Lite are
 * files that the player installs. Without them the game runs with regular FSR.
 */
export const standIns: ReadonlyMap<string, string | undefined> = new Map([
  ["fsr 4.1.2 lite (experimental)", undefined],
  ["dittosr (experimental)", "help.DittoSR"],
  ["noexcuse-sr", "help.NoExcuseMode"],
  ["fsr 4 int8 exact (rx 6000/7000)", "help.NativeFsrExact"],
  ["fsr 4 fp8 exact (rx 9000)", "help.Fp8Exact"],
]);
