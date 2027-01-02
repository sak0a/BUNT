use super::*;

fn steps(took: &[f64]) -> Vec<f64> {
    let mut even = Even::default();
    took.iter().map(|ms| even.step(ms / 1e3) * 1e3).collect()
}

/// The title's thread is held up for 14 ms in a frame of 17, and catches up in the two behind it,
/// while the card hands out its pictures at 17, 20 and 17 ms.
#[test]
fn a_late_call_and_those_that_catch_up_are_steps_of_the_usual_length() {
    let mut took = vec![17.0; 20];
    took.extend([31.0, 10.5, 12.5]);
    took.extend([17.0; 60]);
    let given = steps(&took);
    assert!(given[..20].iter().all(|ms| (ms - 17.0).abs() < 1e-6), "{given:?}");
    assert!(given[20..].iter().all(|ms| (17.0..=18.8).contains(ms)), "{given:?}");
    // The title's time is the clock's again, and was never further off than it may be.
    let sums = |all: &[f64]| all.iter().scan(0.0, |sum, ms| { *sum += ms; Some(*sum) }).collect::<Vec<_>>();
    let apart: Vec<f64> = sums(&took).iter().zip(sums(&given)).map(|(a, b)| a - b).collect();
    assert!(apart.iter().all(|ms| (-1e-6..=25.0).contains(ms)), "{apart:?}");
    assert!(apart.last().unwrap().abs() < 0.1, "{apart:?}");
}

#[test]
fn a_stop_is_passed_on_with_what_was_owed_and_begins_anew() {
    let given = steps(&[17.0, 17.0, 17.0, 17.0, 17.0, 17.0, 35.0, 400.0, 30.0, 12.0, 0.0]);
    let owed = 35.0 - given[6];
    assert!(owed > 15.0, "{given:?}");
    assert!((given[7] - (400.0 + owed)).abs() < 1e-6, "{given:?}");
    // Too few since then to say what is usual.
    assert!((given[8] - 30.0).abs() < 1e-6 && (given[9] - 12.0).abs() < 1e-6 && given[10] == 0.0, "{given:?}");
}

/// A scene that takes longer from one frame to the next: the steps follow, and the time stays
/// within the limit.
#[test]
fn a_lasting_change_is_followed_and_no_clock_goes_back() {
    let mut took = vec![14.0; 12];
    took.extend([40.0; 30]);
    took.extend([8.0; 40]);
    let (given, mut apart) = (steps(&took), 0.0f64);
    for (a, b) in took.iter().zip(&given) {
        apart += a - b;
        assert!(*b >= 0.0 && apart.abs() <= 25.0 + 1e-6, "{given:?}");
    }
    assert!((given[12 + 29] - 40.0).abs() < 1.5, "{given:?}");
    assert!((given.last().unwrap() - 8.0).abs() < 0.5, "{given:?}");
}

#[test]
fn a_step_is_held_against_the_picture_it_moves() {
    let mut shown = Shown::default();
    let begin = Instant::now();
    let at = |ms: u64| begin + Duration::from_millis(ms);
    // Nothing is known of the first, nor of one behind a gap.
    for (number, ms) in [(5, 0), (6, 17), (7, 34), (8, 54), (9, 71), (11, 110), (12, 127)] {
        shown.done(number, at(ms));
    }
    let known: Vec<_> = (4..=13).map(|n| shown.of(n).map(|ms| ms.round())).collect();
    let ms = Some(17.0);
    assert_eq!(known, [None, None, ms, ms, Some(20.0), ms, None, None, ms, None]);
    let step = |pictures, took, even| Step { pictures, took, even };
    let steps = [step(4, 17.0, 17.0), step(5, 17.0, 17.0), step(6, 17.0, 17.0), step(7, 31.0, 18.0), step(10, 400.0, 400.0)];
    let o = off(&steps, &shown, 2);
    assert_eq!((o.frames, o.took_far, o.even_far), (4, 1, 0));
    assert!((o.took - (0.0 + 0.0 + 3.0 + 14.0) / 4.0).abs() < 0.01 && (o.even - (3.0 + 1.0) / 4.0).abs() < 0.01, "{o:?}");
    // Another swap chain counts from one.
    shown.done(1, at(500));
    assert_eq!((shown.of(9), shown.of(1)), (None, None));
    shown.done(2, at(517));
    assert_eq!(shown.of(2).map(|ms| ms.round()), ms);
}

#[test]
fn only_the_two_words_turn_it_on() {
    for (asked, mode) in [("1", Mode::On), (" on ", Mode::On), ("report", Mode::Report), ("0", Mode::Off), ("", Mode::Off), ("yes", Mode::Off)] {
        assert_eq!(Mode::of(Some(asked)), mode, "{asked}");
    }
    assert_eq!(Mode::of(None), Mode::Off);
}

/// All clocks of a frame move by one step, and the title keeps its own unless it is told so.
#[test]
fn each_clock_of_a_frame_gets_the_same_step() {
    let frame = |ms: f32| {
        let step = [(); 7].map(|()| stepped(ms / 1e3) * 1e3);
        assert!(step.iter().all(|s| s.to_bits() == step[0].to_bits()), "{step:?}");
        std::thread::sleep(Duration::from_millis(3));
        step[0]
    };
    // (Off: nothing is even looked at.)
    assert_eq!(frame(31.0), 31.0);
    assert!(lock(&STATE).is_none());
    held(Mode::Report);
    for _ in 0..12 {
        assert!((frame(17.0) - 17.0).abs() < 1e-3);
    }
    assert!((frame(31.0) - 31.0).abs() < 1e-3);
    let steps: Vec<_> = lock(&STATE).as_ref().unwrap().steps.iter().map(|s| (s.took.round(), s.even.round())).collect();
    assert_eq!((steps.len(), steps[12]), (13, (31.0, 18.0)));
    held(Mode::On);
    assert!((17.0..19.0).contains(&frame(10.5)));
    held(Mode::Off);
}
