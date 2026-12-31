use super::super::{BIG_RENDER, OVER, bounded, bounded_at, parts as parts_now, set_reflection_grid};
use super::*;

/// A program in no table: by the render size.
const UNREAD: &str = "39f0e9aeb156a61c";
const GATHER: &str = "2dc364df5d3278b8";
const RESOLVE: &str = "71883e40620a567a";
const BY_CONTENT: &str = "559d9f0184e15fe3";
const FILTER: &str = "63381c3250b287fa";

#[test]
fn only_a_one_asks_for_it() {
    assert!(asked(Some("1")) && asked(Some(" 1 ")));
    for other in [None, Some(""), Some("0"), Some("on"), Some("2")] {
        assert!(!asked(other), "{other:?}");
    }
}

/// The parts of each kind of program, and that no group of the most it asks for is left out.
#[test]
fn the_parts_hold_every_group_of_the_picture() {
    for (size, gather, resolve) in [
        ((1280, 720), 2, 2),
        ((1920, 1088), 2, 2),
        ((2560, 1440), 3, 2),
        ((3440, 1440), 4, 3),
        ((3840, 2160), 5, 3),
        ((7680, 4320), SPLIT, SPLIT),
    ] {
        assert_eq!([GATHER, RESOLVE, BY_CONTENT].map(|h| parts(h, size)), [gather, resolve, SPLIT], "{size:?}");
    }
    let mut seen = 0;
    for w in (320u32..=5120).step_by(16) {
        for h in (200u32..=2880).step_by(16) {
            // As the title counts them, each side rounded up by itself.
            let tiles = w.div_ceil(16) * h.div_ceil(16);
            for hash in OVER {
                let Some(each) = groups_a_tile(hash) else { continue };
                assert!(tiles * each <= parts(hash, (w, h)) * PART, "{hash} {w}x{h}");
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 301 * 168 * 9);
}

#[test]
fn the_larger_of_two_upscalers_counts_and_one_without_a_size_says_nothing() {
    let size = |w: u64, h: u64| w << 32 | h;
    assert_eq!(widest(&[]), 0);
    assert_eq!(widest(&[[2560, 1440], [1920, 1088]]), size(2560, 1440));
    assert_eq!(widest(&[[1920, 1088]]), size(1920, 1088));
    assert_eq!(widest(&[[2560, 1440], [0, 1440]]), 0);
}

/// By the ways the draws and the title's upscaler take, in a process of its own for each output
/// size and with and without the switch. The settings file gives the render size, as the
/// launchers have it: no `JAXE_UPSCALER_SCALE`.
#[test]
fn an_output_drawn_smaller_is_taken_in_the_parts_of_what_is_drawn() {
    const CHILD: &str = "JAXE_TEST_SPLIT_FIT";
    let named = |hash| (bounded(hash).is_none(), parts_now(hash));
    // (Whether a dispatch is taken in parts, and in how many.)
    let told = || [UNREAD, GATHER, RESOLVE, BY_CONTENT, FILTER].map(named);
    if let Ok(case) = std::env::var(CHILD) {
        set_reflection_grid(true);
        let before = told();
        // What the console's gather asks for at 3840x2160, before and without an upscaler.
        let output_goes = [(true, SPLIT), (true, SPLIT), (true, SPLIT), (true, SPLIT), (true, 3)];
        assert_eq!(before, output_goes, "{case}");
        let mut slot = std::ptr::null_mut();
        // The title's description: its kind, what follows, flags, the largest picture in and out.
        let made = |render: [u32; 2], slot: &mut *mut std::ffi::c_void| {
            let mut desc = [0u32; 16];
            desc[0] = 0x0001_0000;
            desc[5..9].copy_from_slice(&[render[0], render[1], 3840, 2160]);
            crate::dlss::create_context(slot, desc.as_ptr().cast(), std::ptr::null());
            assert!(!slot.is_null());
        };
        made([2560, 1440], &mut slot);
        let quality = told();
        if case == "fit" {
            // As made, as at an output of that size. The gather has the two parts it fills and one more.
            assert_eq!(quality, [(false, SPLIT), (true, 3), (true, 2), (true, SPLIT), (false, 2)]);
        } else {
            assert_eq!(quality, output_goes);
        }
        // F10 to native: the larger of the two counts from its first moment on.
        let mut native = std::ptr::null_mut();
        made([3840, 2160], &mut native);
        let both = told();
        assert_eq!(crate::dlss::destroy_context(&mut slot, std::ptr::null()), 0);
        assert_eq!([both, told()], [if case == "fit" {
            [(true, SPLIT), (true, 5), (true, 3), (true, SPLIT), (true, 3)]
        } else {
            output_goes
        }; 2]);
        crate::dlss::destroy_context(&mut native, std::ptr::null());
        assert_eq!(told(), output_goes, "nothing is known without an upscaler");
        return;
    }
    for case in ["fit", "unset"] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "indirect::fit::tests::an_output_drawn_smaller_is_taken_in_the_parts_of_what_is_drawn", "--nocapture"])
            .env(CHILD, case)
            .env("JAXE_RESOLUTION", "3840x2160");
        for name in ["JAXE_SPLIT_FIT", "JAXE_SPLIT_UNREAD", "JAXE_UPSCALER_SCALE", "JAXE_UPSCALER", "JAXE_SPLIT_BINNED_RAYS"] {
            child.env_remove(name);
        }
        if case == "fit" {
            child.env("JAXE_SPLIT_FIT", "1");
        }
        let run = child.output().unwrap();
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && text.contains("1 passed"), "{case}: {text}{}", String::from_utf8_lossy(&run.stderr));
    }
}

/// What is not taken in parts by the output's size is not by the picture's.
#[test]
fn the_picture_adds_no_parts() {
    let split = |hash, size: (u32, u32)| {
        let big = u64::from(size.0) * u64::from(size.1) > BIG_RENDER;
        bounded_at(hash, (size, true), || big, || false).is_none()
    };
    let output = (3840, 2160);
    for picture in [(1280, 720), (1920, 1088), (2560, 1440), (3840, 2160)] {
        for hash in OVER.iter().copied().chain([UNREAD, FILTER, "915ed81ea580a276", "6d7fe7745ab9c6d8"]) {
            assert!(split(hash, output) || !split(hash, picture), "{hash} {picture:?}");
        }
    }
}
