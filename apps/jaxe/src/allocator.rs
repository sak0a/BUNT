//! What mimalloc (the program's allocator, `main.rs`) is told at the start.

use std::ffi::{c_int, c_long};

use mimalloc::sys::{
    mi_option_arena_purge_immediate_size, mi_option_arena_purge_mult, mi_option_remap_threshold,
    mi_option_set_default,
};

/// Three defaults of mimalloc 3.7.3 put back to what 3.3.2 did, which every
/// figure of ours was taken with:
/// - freed memory goes back to the system after the purge delay of 1 s, not
///   after four times that;
/// - and so do ranges of 32 MiB and more, which 3.7.3 gives back at once: a
///   buffer of that size taken again every frame would be committed and
///   zeroed anew each time;
/// - a block of 32 MiB and more grows as any other; 3.7.3 moves it to a
///   reservation of its own, twice its size.
///
/// The two sizes are in KiB; `i32::MAX` of them is 2 TiB, 0 is off.
const DEFAULTS: [(c_int, c_long); 3] = [
    (mi_option_arena_purge_mult, 1),
    (mi_option_arena_purge_immediate_size, i32::MAX as c_long),
    (mi_option_remap_threshold, 0),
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
}

/// See [`first_thread::a_thread_may_get_the_address_of_one_that_ended_before_main`].
#[cfg(all(test, windows))]
#[path = "allocator/first_thread.rs"]
mod first_thread;
