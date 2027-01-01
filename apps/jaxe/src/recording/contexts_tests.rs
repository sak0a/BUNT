use super::*;

/// The image has the masks where the title's code names them, and the array by rank is the one of the threads' table.
#[test]
fn the_places_are_those_the_title_s_code_names() {
    let h = jaxe_game::hooks::hooks(jaxe_game::KNOWN_BUILDS[0].blake3).unwrap();
    let (t, s) = (h.render_phases.unwrap().contexts, h.subrender.unwrap());
    // mov byte [rip + to], 0x1F
    let [0xC6, 0x05, to @ .., 0x1F] = s.context_slots.old else { panic!("another instruction") };
    let to = i32::from_le_bytes(to.try_into().unwrap());
    assert_eq!((s.context_slots.rva + s.context_slots.old.len()).wrapping_add_signed(to as isize), t.drawing_free);
    let by_rank = s.tables.iter().find(|t| matches!(t.by, jaxe_game::subrender::By::Rank)).unwrap();
    assert_eq!((by_rank.rva, by_rank.stride, by_rank.len), (t.pages_kept, 4, 4 * crate::subrender::BUILT));
    // Five that draw and six for the compute queues: the sixth that draws has the first number of those.
    assert_eq!((t.second_from, t.numbers), (crate::subrender::BUILT, crate::subrender::BUILT + 6));
}

#[test]
fn what_is_free_in_every_frame_is_told_once_until_it_changes() {
    const CHILD: &str = "JAXE_TEST_RECORDING_CONTEXTS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recording::contexts::tests::what_is_free_in_every_frame_is_told_once_until_it_changes"])
            .envs([(CHILD, "1"), ("JAXE_RECORD_TIMES", "1")])
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && out.contains("1 passed"),
            "{out}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    // The masks, the table of three, the pages, and a context at 0x100 and one at 0x110 whose number is past the table.
    let image: &'static [AtomicU32; 0x50] = Box::leak(Box::new([const { AtomicU32::new(0) }; 0x50]));
    let base = image.as_ptr() as usize;
    let places = |free: u32| image[0].store(0x20 << 8 | free << 16, Relaxed);
    image[0x80 / 4].store(46, Relaxed);
    (image[0x100 / 4].store(1, Relaxed), image[0x104 / 4].store(3, Relaxed));
    (image[0x110 / 4].store(0xFF, Relaxed), image[0x114 / 4].store(u32::MAX, Relaxed));
    let offsets = [0, 4, 0, 1, 2];
    let [number_at, place_at, drawing_free, second_free, places_free] = offsets;
    install(
        Contexts {
            number_at,
            place_at,
            drawing_free,
            second_free,
            second_from: 5,
            places_free,
            last_lists: 8,
            numbers: 3,
            pages_kept: 0x80,
        },
        base,
    );
    assert_eq!(says(), None, "no job yet");
    // A place that was taken in one frame is not free, whatever the last frame says.
    for free in [0xF00, 0xC00, 0xF00] {
        places(free);
        looks();
    }
    let one = |changes: bool| {
        // SAFETY: the two contexts of the test's.
        let before = unsafe { begins(base + 0x100, base + 0x110) };
        if changes {
            image[(8 + 8) / 4].fetch_add(1, Relaxed);
        }
        ends(before);
    };
    (one(false), one(false));
    let line = says().unwrap();
    assert_eq!(
        line,
        "contexts by number: those that draw 1 in place 3; those for compute queues 255 in place -1. Free in every frame: numbers none \
         and 10, places 10 11. Jobs in which a number's entry in the table of last lists changed: drawing 1: 0 %; for compute queues \
         none. Pages kept for the oldest jobs: 46"
    );
    assert_eq!(says(), None, "nothing new");
    one(true);
    assert!(says().unwrap().contains("drawing 1: 40 %;"));
    // A job without contexts is none of a recording thread's.
    // SAFETY: none are read.
    assert!(unsafe { begins(0, 0) }.0.iter().all(Option::is_none));
}
