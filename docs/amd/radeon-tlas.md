# Radeon ray tracing builds

BUNT rebuilds top-level acceleration structures by default on Radeon devices with host ray tracing. Set `BUNT_RT_FULL_TLAS=0` before launch to restore the old update behavior. Unset it to use the adapter default. The Navi 2x batch guard stays independent. Leave `BUNT_RT_NO_UPDATE` unset to keep compatible bottom-level refits.

The host sizes the full build before placing it, preserves update eligibility and reserves the larger scratch requirement. A valid but short TLAS scratch allocation uses private list memory. Invalid pointers still fail. Bottom-level refits require matching build flags, compaction policy and geometry layout. Cloning and compaction retain the original layout.

Adapted from [Vodka v0.9.0](https://github.com/skuza-oss/vodka/blob/v0.9.0/crates/larp-gpu/src/rt.rs), including the work of iceboerg00 and VGLALALA in [#1160](https://github.com/skuza-oss/vodka/pull/1160).

Run the hardware check on a Radeon DXR 1.1 device.

```powershell
cargo test --locked -p bunt-gpu --lib rt::radeon_build_tests -- --include-ignored --test-threads=1
```

This submits an empty TLAS twice, with a short scratch range on the second build. For gameplay, compare the same save loaded with RT on, dense traffic and a fast drive. Check reflections, dropped structures, device health, memory use and frame-time tails before release.
