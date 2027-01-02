//! What mimalloc (the program's allocator, `main.rs`) is told at the start.

use std::ffi::{c_int, c_long};

use mimalloc::sys::{
    mi_option_arena_purge_immediate_size, mi_option_arena_purge_mult, mi_option_remap_threshold,
    mi_option_set_default, mi_option_stats_merge_threshold,
};

/// Four defaults of mimalloc 3.7.3 put back to what 3.3.2 did, which every
/// figure of ours was taken with:
/// - freed memory goes back to the system after the purge delay of 1 s, not
///   after four times that;
/// - and so do ranges of 32 MiB and more, which 3.7.3 gives back at once: a
///   buffer of that size taken again every frame would be committed and
///   zeroed anew each time;
/// - a block of 32 MiB and more grows as any other; 3.7.3 moves it to a
///   reservation of its own, twice its size;
/// - a thread's statistics go to the process's when it ends; 3.7.3 adds them
///   up after every 4 MiB, which for blocks of a megabyte was half their cost.
///
/// The first two sizes are in KiB; `i32::MAX` of them is 2 TiB, 0 is off. One
/// more is set as the crate is built: `MIMALLOC_DEFINES` in
/// `.cargo/config.toml`.
const DEFAULTS: [(c_int, c_long); 4] = [
    (mi_option_arena_purge_mult, 1),
    (mi_option_arena_purge_immediate_size, i32::MAX as c_long),
    (mi_option_remap_threshold, 0),
    (mi_option_stats_merge_threshold, 0),
];

/// Sets [`DEFAULTS`]. A `MIMALLOC_*` environment variable of the player's
/// stays in force. mimalloc reads each of these when it frees or grows such a
/// block, so the start of `main` is early enough.
pub fn hold_defaults() {
    for (option, value) in DEFAULTS {
        // SAFETY: options of this mimalloc; the call allocates nothing.
        unsafe { mi_option_set_default(option, value) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_held_and_the_purge_delay_is_the_allocators() {
        if std::env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("MIMALLOC_")) {
            return;
        }
        hold_defaults();
        for (option, value) in DEFAULTS {
            // SAFETY: an option of this mimalloc.
            let now = unsafe { mimalloc::sys::mi_option_get(option) };
            assert_eq!(now, value, "option {option}");
        }
        // SAFETY: as above.
        let delay = unsafe { mimalloc::sys::mi_option_get(mimalloc::sys::mi_option_purge_delay) };
        assert_eq!(delay, 1000, "3.3.2's own, in ms");
    }

    /// Blocks of 100 KiB lie side by side in a page of many. In pages of
    /// their own each begins at a slice of 64 KiB, so 128 KiB after the last.
    #[test]
    fn blocks_of_a_hundred_kib_share_their_pages() {
        let blocks: Vec<_> = (0..16)
            .map(|_| Vec::<u8>::with_capacity(100 << 10))
            .collect();
        let mut at: Vec<_> = blocks.iter().map(|b| b.as_ptr() as usize).collect();
        at.sort_unstable();
        let nearest = at.windows(2).map(|w| w[1] - w[0]).min().unwrap();
        assert!(
            nearest < 120 << 10,
            "{nearest} bytes apart: built without MIMALLOC_DEFINES of .cargo/config.toml"
        );
    }
}

/// See [`first_thread::a_thread_may_get_the_address_of_one_that_ended_before_main`].
#[cfg(all(test, windows))]
#[path = "allocator/first_thread.rs"]
mod first_thread;
