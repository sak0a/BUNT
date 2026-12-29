use super::*;

const NONE: Note = Note {
    given: 0,
    of: 0,
    losses: 0,
};

#[test]
fn a_sample_is_spread_over_all_and_differs_between_runs() {
    for (len, offset) in [
        (1, 0),
        (5, 3),
        (96, 0),
        (97, 1_000_003),
        (84_557, 0),
        (84_557, 12_345),
    ] {
        let mut at: Vec<_> = sampled(len, offset).collect();
        assert_eq!(at.len(), len.min(SAMPLE));
        at.sort_unstable();
        at.dedup();
        assert_eq!(at.len(), len.min(SAMPLE), "each once");
        assert!(at.iter().all(|&i| i < len));
        // No stretch of the list is left out.
        assert!(
            at.windows(2).all(|w| w[1] - w[0] <= len / SAMPLE + 1),
            "{len} {offset}"
        );
    }
    assert_ne!(sampled(1000, 0).next(), sampled(1000, 7).next());
}

#[test]
fn a_warm_driver_gets_nothing_and_an_empty_one_gets_all() {
    // A few in a hundred are slow with the cache in place.
    assert_eq!(judge(96, 96, 4, NONE), (Verdict::Kept, NONE));
    assert_eq!(judge(96, 96, 13, NONE).0, Verdict::Kept);
    assert_eq!(judge(96, 96, 14, NONE), (Verdict::Fill, NONE));
    assert_eq!(judge(96, 96, 96, NONE).0, Verdict::Fill);
    // Draws took most of the sample, or nothing could be created: no verdict.
    assert_eq!(judge(96, 47, 47, NONE).0, Verdict::Unknown);
    assert_eq!(judge(0, 0, 0, NONE).0, Verdict::Unknown);
}

#[test]
fn a_driver_that_keeps_nothing_is_given_up_after_two_whole_losses() {
    let whole = |note: Note| Note {
        given: 5000,
        of: 5000,
        ..note
    };
    let (verdict, first) = judge(96, 96, 60, NONE);
    assert_eq!((verdict, first.losses), (Verdict::Fill, 0));
    let (verdict, second) = judge(96, 96, 60, whole(first));
    assert_eq!((verdict, second.losses), (Verdict::Fill, 1));
    let (verdict, third) = judge(96, 96, 60, whole(second));
    assert_eq!((verdict, third.losses), (Verdict::GivenUp, 2));
    // It stays so, until a start finds something kept.
    assert_eq!(judge(96, 96, 60, third), (Verdict::GivenUp, third));
    let (verdict, kept) = judge(96, 96, 2, third);
    assert_eq!((verdict, kept.losses), (Verdict::Kept, 0));
    assert_eq!(judge(96, 96, 60, whole(kept)).0, Verdict::Fill);
}

#[test]
fn a_run_cut_short_is_no_loss() {
    let mut note = NONE;
    for given in [0, 100, 2500, 4499] {
        note = Note {
            given,
            of: 5000,
            ..note
        };
        let (verdict, next) = judge(96, 96, 60, note);
        assert_eq!((verdict, next.losses), (Verdict::Fill, 0), "{given}");
        note = next;
    }
}

#[test]
fn only_a_whole_note_of_this_card_and_folder_is_read() {
    let dir = std::env::temp_dir().join(format!("jaxe-driver-fill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let here = "a".repeat(32);
    let note = Note {
        given: 256,
        of: 80_000,
        losses: 1,
    };
    write(&dir, &here, note);
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(parse(&text, &here), Some(note));
    assert_eq!(parse(&text, &"b".repeat(32)), None);
    for bad in [
        "",
        "JAXE-FILL-1",
        &text[..text.len() - 3],
        "JAXE-FILL-1 a 1 2 3",
        &format!("{text} 4"),
    ] {
        assert_eq!(parse(bad, &here), None, "{bad:?}");
    }
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "no temporary file is left"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
