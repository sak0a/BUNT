use super::*;

const SUBMIT: u32 = 1;
const RENDER: u32 = 2;
const WORKER: u32 = 3;
const HOLDS: u32 = 4;

fn job(thread: u32, begin: u64, end: u64) -> Job {
    let role = [(SUBMIT, 2), (RENDER, 1)].into_iter().find(|r| r.0 == thread).map(|r| r.1);
    Job { thread, role, begin, end, stood: Some(0), line: 1 }
}

/// The presenting thread stood for the render thread, and that for a worker: from 20 ms on the
/// frame's end was behind what the render thread did.
fn frame() -> Taken {
    Taken::for_test([10_000, 40_000], SUBMIT, &[(SUBMIT, [9_000, 38_000], (RENDER, 37_000)), (RENDER, [12_000, 20_000], (WORKER, 19_800))])
}

#[test]
fn only_what_the_frames_end_was_behind_is_held_against_the_jobs() {
    let of = |jobs: &[Job]| sum(jobs, Some(&frame())).held.unwrap();
    // Three in a row, and the first took the millisecond that a limit gives: it takes the others off.
    let all = [job(RENDER, 21_000, 23_000), job(RENDER, 23_000, 24_500), job(RENDER, 24_500, 27_000)];
    assert_eq!(of(&all), [6_000, 4_000]);
    // Short ones have it for themselves, until they have spent it.
    let short = [job(RENDER, 21_000, 21_400), job(RENDER, 21_400, 22_000), job(RENDER, 22_000, 22_300)];
    assert_eq!(of(&short), [1_300, 300]);
    // One before the render thread's wait, one of a thread nobody waited for, one behind the last wait for it.
    assert_eq!(of(&[job(RENDER, 10_500, 11_500)]), [0, 0]);
    assert_eq!(of(&[job(HOLDS, 21_000, 30_000)]), [0, 0]);
    assert_eq!(of(&[job(RENDER, 37_500, 39_000)]), [0, 0]);
    // The last of it was of no use to anybody: the present's thread had gone on.
    assert_eq!(of(&[job(RENDER, 36_000, 39_000)]), [1_000, 0]);
    // The worker's own, which reaches into the frame before.
    assert_eq!(of(&[job(WORKER, 8_000, 13_000)]), [3_000, 0]);
    assert_eq!(of(&[]), [0, 0]);
}

/// The way back leaves the job for who held the lock it stood for. That time is the job's all the
/// same: without the job nobody would have stood there.
#[test]
fn what_a_job_waits_for_is_its_own_time() {
    let waits = [(SUBMIT, [9_000, 38_000], (RENDER, 37_000)), (RENDER, [25_000, 29_000], (HOLDS, 28_900))];
    let t = Taken::for_test([10_000, 40_000], SUBMIT, &waits);
    assert_eq!(sum(&[job(RENDER, 24_000, 30_000)], Some(&t)).held, Some([6_000, 0]));
}

#[test]
fn a_frames_jobs_are_summed_by_thread() {
    let jobs = [
        Job { line: 3, ..job(RENDER, 0, 700) },
        Job { stood: Some(150), line: 2, ..job(RENDER, 700, 1_900) },
        Job { role: Some(0), ..job(7, 0, 50) },
        job(9, 0, 20),
    ];
    let s = sum(&jobs, None);
    assert_eq!(s, Sum { jobs: 4, by: [50, 1_900, 20], most: 1_200, stood: Some(150), line: 3, held: None });
    // One whose cycles are not told: then no sum is.
    assert_eq!(sum(&[jobs[0], Job { stood: None, ..jobs[1] }], None).stood, None);
    assert_eq!(sum(&[], None), Sum { stood: Some(0), ..Sum::default() });
}

#[test]
fn the_drives_line_has_the_frames_of_the_game_alone() {
    let mut drive = Drive::NONE;
    assert_eq!(drive.line(), None);
    let many = [job(RENDER, 0, 900), job(RENDER, 900, 1_100), job(RENDER, 1_100, 3_600)];
    drive.add(&many, false);
    assert_eq!(drive.line(), None, "nothing but a loading screen");
    drive.add(&many, true);
    drive.add(&[], true);
    drive.add(&many[..1], true);
    assert_eq!(
        drive.line().unwrap(),
        "the title's texture jobs in 3 frames of the game: 4 in 2 of them, 4.5 ms in all, the longest 2.50 ms; the most in one \
         frame 3 and 3.60 ms; 1 frames spent more than 1 ms, and 2.5 ms began behind that; 3 more while loading"
    );
}
