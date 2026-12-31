//! `JAXE_WHOLE_WAVES=1`: compute programs that ask for the console's waves of 64 lanes on a Radeon.
//!
//! The console runs these programs in waves of 64. Where a program's lanes never meet, its
//! translation says nothing of the width, and AMD's driver takes the one it likes. Each program
//! below was timed both ways on an RX 9070 at 2560 x 1440 and was faster in waves of 64: 0.755 ms
//! of a frame against 0.557 for all of them (the author's figures, not measured here). The threads,
//! the code and the results are the same, only `WaveSize(64)` is declared. A program whose code
//! needs whole waves asks for them by itself, listed or not.
//!
//! The list and its times are from Mandy 6ea5b5d9 (GPL-3.0-or-later). Two of its programs are left
//! out, as our own shaders run in their place: b58eb3ca6ee46427 and 0908c3a85098c08c.
//!
//! Off unless `1`. This file is a part of the key of the listed programs while it is on, and of no
//! other program's.
use std::sync::OnceLock;

/// The milliseconds of a frame each took in waves of 32 and of 64.
const LISTED: &[(u64, f32, f32)] = &[
    (0x8cb2_7ccf_2d50_c606, 0.181, 0.146),
    (0xc381_deae_d1ad_b29e, 0.049, 0.025),
    (0x6802_9c67_dca0_1425, 0.047, 0.033),
    (0x4fb4_1636_9fc5_0b6e, 0.037, 0.025),
    (0x0016_7d58_cc5a_78d7, 0.034, 0.023),
    (0x53bf_43a0_abcc_da0e, 0.027, 0.017),
    (0x6bb4_93a3_9685_ddcc, 0.071, 0.061),
    (0x09a7_3f5b_cb3e_e2e8, 0.033, 0.024),
    (0x1171_43a2_78e9_a631, 0.056, 0.048),
    (0xe10b_afd8_8a74_67ad, 0.012, 0.004),
    (0x565c_c0b3_8920_b229, 0.017, 0.010),
    (0xef05_293f_6107_fc99, 0.023, 0.016),
    (0x9f01_7d90_1137_7efa, 0.017, 0.011),
    (0x7ddd_1b51_1732_d145, 0.028, 0.023),
    (0x11bb_ed94_ee7a_3243, 0.023, 0.018),
    (0x87bf_9e3f_2bf2_f052, 0.010, 0.005),
    (0xdce0_85c0_7b94_14b6, 0.025, 0.021),
    (0x5ee3_4f7a_7bda_e85b, 0.005, 0.001),
    (0x914e_8614_1fa3_b37f, 0.020, 0.016),
    (0x5d11_3aa6_8307_60b6, 0.018, 0.015),
    (0x0452_fc2d_2e2f_c4c3, 0.005, 0.001),
    (0xd46d_fa0a_9022_64ca, 0.017, 0.014),
];

#[cfg(test)]
thread_local! {
    static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// A program taken for a listed one.
    static TEST_LISTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn listed(hash: u64) -> bool {
    #[cfg(test)]
    if hash != 0 && TEST_LISTED.get() == hash {
        return true;
    }
    LISTED.iter().any(|&(listed, ..)| listed == hash)
}

fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked(std::env::var("JAXE_WHOLE_WAVES").ok().as_deref()))
}

/// Whether the host is a Radeon that runs waves of 64 lanes, and the forms are not those for 32.
fn host_fits() -> bool {
    use crate::emit::lower;
    // (the tests' host says nothing of its waves)
    (cfg!(test) || lower::host_runs_wave64())
        && lower::host_is_amd_vendor()
        && !lower::host_uses_wave32()
}

/// Whether `hash` asks for whole waves on this host, if its code allows it ([`lanes`]).
fn selected(hash: u64) -> bool {
    listed(hash) && on() && host_fits()
}

/// The width the program being lowered asks for, where its own code does not need one: only a
/// program of the console's 64-lane waves, in groups that fill them.
pub(in crate::emit) fn lanes(wave64: bool, group: u32) -> Option<u32> {
    (wave64 && group != 0 && group.is_multiple_of(64) && selected(super::current_hash()))
        .then_some(64)
}

/// Keys the programs of the list while the switch is on, and no other.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let selected = selected(hash);
    if selected {
        f.0.update(b"whole-waves-v1");
        f.0.update(include_bytes!("whole_waves.rs"));
    }
    selected
}

#[cfg(test)]
#[path = "whole_waves_tests.rs"]
mod tests;
