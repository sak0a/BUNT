//! The queue's own methods around a held-back submission. An empty packet
//! stands in for the lists, so no device is needed, and none is there where a
//! packet is handed over: what is observed is the fence, the present's return
//! and the count of handoffs.
use super::*;
use crate::shortcuts::counted;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, TryLockError};

type Stop = (Sender<()>, Receiver<()>);
static STOP: Mutex<Option<Stop>> = Mutex::new(None);

/// From `flush_taken`: the packet has left its queue and the host does not have it yet.
pub(super) fn handoff() {
    let stop = lock(&STOP).take();
    if let Some((reached, go)) = stop {
        reached.send(()).unwrap();
        go.recv().unwrap();
    }
}

/// The next handoff stops there: when it has, and the word to go on.
fn stop_next() -> (Receiver<()>, Sender<()>) {
    let (reached, at) = channel();
    let (go, resume) = channel();
    *lock(&STOP) = Some((reached, resume));
    (at, go)
}

/// The registry and the counters are the process's.
pub(super) fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = lock(&ONE);
    assert!(lock(&PENDING_QUEUES).is_empty());
    one
}

pub(super) fn new_queue() -> usize {
    let mut out: This = std::ptr::null();
    let desc = QueueDesc {
        kind: 0,
        priority: 0,
        flags: 0,
        nodes: 1,
    };
    assert_eq!(
        create(std::ptr::null(), &desc, &QUEUE_IIDS[0], &mut out),
        S_OK
    );
    out as usize
}

pub(super) fn new_fence() -> usize {
    let mut out: This = std::ptr::null();
    assert_eq!(
        crate::fence::create(
            std::ptr::null(),
            0,
            0,
            &crate::fence::FENCE_IIDS[0],
            &mut out
        ),
        S_OK
    );
    out as usize
}

fn packet() -> Pending {
    Pending {
        taken: Vec::new(),
        order: Vec::new(),
        host_queue: 0,
        at: Instant::now(),
        merged: 1,
    }
}

fn hold_back(q: usize) {
    let slot = &queue(q as This).pending;
    let mut held = lock(slot);
    pending::list(&PENDING_QUEUES, slot);
    *held = Some(packet());
}

fn within(wait: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + wait;
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    done()
}
const SOON: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(20);

#[test]
fn a_signal_stays_behind_a_submission_the_present_is_handing_over() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let (q, other, fence, free) = (new_queue(), new_queue(), new_fence(), new_fence());
    hold_back(q);
    let (at, go) = stop_next();
    let (early, control) = std::thread::scope(|s| {
        s.spawn(|| present(q as This, 0, std::ptr::null(), std::ptr::null()));
        at.recv_timeout(LONG).unwrap();
        s.spawn(|| signal(q as This, fence as This, 7));
        let early = within(SOON, || crate::fence::value(fence as This) == 7);
        // Another queue's signal has nothing to wait for.
        s.spawn(|| signal(other as This, free as This, 9));
        let control = within(LONG, || crate::fence::value(free as This) == 9);
        go.send(()).unwrap();
        (early, control)
    });
    assert_eq!(crate::fence::value(fence as This), 7);
    assert!(control, "a signal on another queue was held up");
    assert!(
        !early,
        "the fence was set before the host had the submission"
    );
    assert_eq!((release(q as This), release(other as This)), (0, 0));
}

#[test]
fn a_present_stays_behind_a_submission_a_signal_is_handing_over() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let (q, fence) = (new_queue(), new_fence());
    hold_back(q);
    let (at, go) = stop_next();
    let shown = AtomicBool::new(false);
    let early = std::thread::scope(|s| {
        s.spawn(|| signal(q as This, fence as This, 7));
        at.recv_timeout(LONG).unwrap();
        s.spawn(|| {
            present(q as This, 0, std::ptr::null(), std::ptr::null());
            shown.store(true, Ordering::SeqCst);
        });
        let early = within(SOON, || shown.load(Ordering::SeqCst));
        go.send(()).unwrap();
        early
    });
    assert!(shown.load(Ordering::SeqCst));
    assert!(!early, "the present passed a submission made before it");
    assert_eq!(release(q as This), 0);
}

#[test]
fn only_the_last_release_hands_over_what_the_queue_held_back() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let q = new_queue();
    hold_back(q);
    object::add_ref(q as This);
    let sent = MERGE_FLUSHED.load(Ordering::SeqCst);
    assert_eq!(release(q as This), 1);
    assert_eq!(MERGE_FLUSHED.load(Ordering::SeqCst), sent);
    assert_eq!(lock(&PENDING_QUEUES).len(), 1);
    assert_eq!(release(q as This), 0);
    assert!(lock(&PENDING_QUEUES).is_empty());
    assert_eq!(
        MERGE_FLUSHED.load(Ordering::SeqCst),
        sent + 1,
        "the submission was dropped"
    );
}

#[test]
fn a_queue_released_during_a_present_is_sent_once_and_not_read_again() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let (first, later) = (new_queue(), new_queue());
    hold_back(first);
    hold_back(later);
    let sent = MERGE_FLUSHED.load(Ordering::SeqCst);
    let (at, go) = stop_next();
    std::thread::scope(|s| {
        s.spawn(|| present(first as This, 0, std::ptr::null(), std::ptr::null()));
        at.recv_timeout(LONG).unwrap();
        assert_eq!(release(later as This), 0);
        go.send(()).unwrap();
    });
    assert!(lock(&PENDING_QUEUES).is_empty());
    assert_eq!(
        MERGE_FLUSHED.load(Ordering::SeqCst),
        sent + 2,
        "a submission was dropped or sent twice"
    );
    assert_eq!(release(first as This), 0);
}

#[test]
fn a_present_that_waits_for_a_busy_queue_holds_no_lock_a_submission_needs() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let q = new_queue();
    hold_back(q);
    let (registry, releasing) = std::thread::scope(|s| {
        // As `submit_cut` holds it while it sends the older submission.
        let slot = lock(&queue(q as This).pending);
        s.spawn(|| present(q as This, 0, std::ptr::null(), std::ptr::null()));
        std::thread::sleep(SOON);
        let registry = !matches!(PENDING_QUEUES.try_lock(), Err(TryLockError::WouldBlock));
        let releasing = !matches!(RELEASING.try_lock(), Err(TryLockError::WouldBlock));
        drop(slot);
        (registry, releasing)
    });
    assert!(
        registry,
        "submit_cut would wait for the registry and the present for the queue: deadlock"
    );
    assert!(
        releasing,
        "every pass over the waiting queues would wait too"
    );
    assert_eq!(release(q as This), 0);
}

#[test]
fn with_nothing_held_back_a_signal_and_a_present_pass_at_once() {
    let _one = alone();
    let (q, fence) = (new_queue(), new_fence());
    let sent = MERGE_FLUSHED.load(Ordering::SeqCst);
    assert_eq!(signal(q as This, fence as This, 3), S_OK);
    assert!(within(LONG, || crate::fence::value(fence as This) == 3));
    assert_eq!(
        present(q as This, 0, std::ptr::null(), std::ptr::null()),
        S_OK
    );
    assert_eq!(release(q as This), 0);
    assert_eq!(MERGE_FLUSHED.load(Ordering::SeqCst), sent);
}

/// `q` stands at a wait for the qword at `at` to be 1, as behind a list cut at one.
fn stand_at(q: usize, at: &'static AtomicU64) {
    lock(&queue(q as This).held).push(Held::Value(crate::list::ValueWait::for_qword(at, 1), presented()));
    waiting_add(q);
}

fn show(q: usize) {
    present(q as This, 0, std::ptr::null(), std::ptr::null());
}

#[test]
fn a_present_leaves_the_other_queues_at_their_waits() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    static OWN: AtomicU64 = AtomicU64::new(0);
    static OTHERS: AtomicU64 = AtomicU64::new(0);
    let (graphics, compute, copy) = (new_queue(), new_queue(), new_queue());
    let (shown, done, copied, gate) = (new_fence(), new_fence(), new_fence(), new_fence());
    let at = |fence: usize| crate::fence::value(fence as This);

    stand_at(graphics, &OWN);
    signal(graphics as This, shown as This, 5);
    // One stands at a memory value, one at a fence.
    stand_at(compute, &OTHERS);
    signal(compute as This, done as This, 7);
    wait(copy as This, gate as This, 1);
    signal(copy as This, copied as This, 9);
    show(graphics);
    // Control: the queue that presents runs on, as before.
    assert_eq!(at(shown), 5);
    assert_eq!([Cut::PresentHeld, Cut::ValuePassed, Cut::WaitGivenUp].map(counted), [1, 1, 0]);
    assert_eq!(
        (at(done), at(copied)),
        (0, 0),
        "a queue ran past a wait of its own for another queue's present"
    );

    // Each goes on once its wait is met: the memory value with no call behind it.
    OTHERS.store(1, Ordering::SeqCst);
    assert!(within(LONG, || at(done) == 7));
    assert_eq!(at(copied), 0);
    crate::fence::signal(gate as This, 1);
    assert_eq!(at(copied), 9);
    assert!(!WAITING_NONEMPTY.load(Ordering::SeqCst));
    for q in [graphics, compute, copy] {
        assert_eq!(release(q as This), 0);
    }
}

/// Submissions the queue holds.
fn held_back(q: usize) -> usize {
    let held = lock(&queue(q as This).held);
    held.iter().filter(|h| matches!(h, Held::Run(..))).count()
}

/// A value that never comes, waited for in every frame: each frame's work is two frames late
/// and no more, and no pile of them runs at once.
#[test]
fn a_wait_nothing_meets_is_given_up_after_two_presents() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    static NEVER: AtomicU64 = AtomicU64::new(0);
    let (graphics, compute, done) = (new_queue(), new_queue(), new_fence());
    let at = || crate::fence::value(done as This);
    let mut most = 0;
    for frame in 1..=20 {
        stand_at(compute, &NEVER);
        lock(&queue(compute as This).held).push(Held::Run(Vec::new(), Vec::new(), [0; 2]));
        signal(compute as This, done as This, frame);
        most = most.max(held_back(compute));
        show(graphics);
        assert!(at() < frame, "given up at the first present: frame {frame}");
        assert!(within(LONG, || at() >= frame - 1), "frame {frame} is presented, that before it stands");
    }
    assert_eq!(most, 2);
    assert_eq!(counted(Cut::WaitGivenUp), 19);
    for q in [graphics, compute] {
        assert_eq!(release(q as This), 0);
    }
}

/// Waits are given up so many times sooner than after [`GIVES_UP`].
pub(super) static HASTE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

fn hasten() -> Duration {
    HASTE.store(10, Ordering::Relaxed);
    gives_up()
}

/// The longest freeze seen was 1.5 s. Graphics stands at the processor's gate meanwhile, and
/// what it holds reads what the title's threads have yet to write.
#[test]
fn a_gate_stored_after_a_freeze_is_waited_for() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    static GATE: AtomicU64 = AtomicU64::new(0);
    let (graphics, shown) = (new_queue(), new_fence());
    let at = || crate::fence::value(shown as This);
    stand_at(graphics, &GATE);
    signal(graphics as This, shown as This, 1);
    release_held(None, Releaser::Queue);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(at(), 0, "the frame's work ran before its gate was stored");
    GATE.store(1, Ordering::SeqCst);
    // Control: with no present either, once it is there.
    assert!(within(LONG, || at() == 1));
    assert_eq!([Cut::WaitGivenUp, Cut::ValuePassed].map(counted), [0, 0]);
    assert_eq!(release(graphics as This), 0);
}

/// Where the watcher stands still too, a paused or sleeping PC, no time passes for the waits.
#[test]
fn a_pause_of_everything_is_no_time_waited() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let most = hasten();
    static NEVER: AtomicU64 = AtomicU64::new(0);
    let (graphics, shown) = (new_queue(), new_fence());
    let at = || crate::fence::value(shown as This);
    stand_at(graphics, &NEVER);
    signal(graphics as This, shown as This, 1);
    release_held(None, Releaser::Queue);
    let paused = lock(&STANDS.0);
    std::thread::sleep(3 * most);
    drop(paused);
    let began = Instant::now();
    // Control: the time runs again from there.
    assert!(within(LONG, || at() == 1));
    let took = began.elapsed();
    assert!(took >= most / 2, "the pause was counted: given up {took:?} after it");
    assert_eq!(release(graphics as This), 0);
}

/// A title that waits for a queue does not present meanwhile.
#[test]
fn a_wait_nothing_meets_is_given_up_without_a_present() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let most = hasten();
    static NEVER: AtomicU64 = AtomicU64::new(0);
    let (compute, other) = (new_queue(), new_queue());
    let (done, never, copied) = (new_fence(), new_fence(), new_fence());
    let at = |fence: usize| crate::fence::value(fence as This);

    // A pipeline is being made for the frame that would meet the wait: nobody gives it up.
    crate::pipeline::title_waits_for_test(true);
    stand_at(compute, &NEVER);
    signal(compute as This, done as This, 1);
    release_held(None, Releaser::Queue);
    std::thread::sleep(most + most / 2);
    assert_eq!(at(done), 0);
    crate::pipeline::title_waits_for_test(false);
    let began = Instant::now();
    assert!(within(LONG, || at(done) == 1), "the game stands for good");
    assert!(began.elapsed() >= most / 2);

    // At a fence alone, which no thread of ours reads.
    wait(other as This, never as This, 1);
    signal(other as This, copied as This, 1);
    let began = Instant::now();
    assert!(within(LONG, || at(copied) == 1));
    assert!(began.elapsed() >= most / 2);
    assert_eq!([Cut::WaitGivenUp, Cut::ValuePassed, Cut::FencePassed].map(counted), [2, 1, 1]);
    for q in [compute, other] {
        assert_eq!(release(q as This), 0);
    }
}

/// The card can be frames behind. A fence that waits for it alone is not given up, nor one
/// another queue will signal once that has come.
#[test]
fn a_fence_in_the_air_is_waited_for() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let most = hasten();
    let (graphics, compute, copy) = (new_queue(), new_queue(), new_queue());
    let (drawn, done, copied) = (new_fence(), new_fence(), new_fence());
    crate::host::stand_in::in_the_air(&[(crate::queues::GRAPHICS, 10)]);
    signal(graphics as This, drawn as This, 1);
    wait(compute as This, drawn as This, 1);
    signal(compute as This, done as This, 1);
    wait(copy as This, done as This, 1);
    signal(copy as This, copied as This, 1);
    for _ in 0..3 * OUTLIVES {
        show(graphics);
    }
    std::thread::sleep(most + most / 2);
    let at = |fence: usize| crate::fence::value(fence as This);
    assert_eq!((at(done), at(copied)), (0, 0));
    assert_eq!(counted(Cut::WaitGivenUp), 0);
    crate::host::stand_in::in_the_air(&[]);
    crate::fence::signal(drawn as This, 1);
    assert_eq!((at(done), at(copied)), (1, 1));
    for q in [graphics, compute, copy] {
        assert_eq!(release(q as This), 0);
    }
}

static RAN: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());

/// From `release_held`: a held submission is sent behind these fence values.
pub(super) fn ran(after: [u64; 2]) {
    lock(&RAN).push(after);
}

#[test]
fn a_present_keeps_the_order_of_a_fence_signalled_in_the_air() {
    use crate::queues::{COMPUTE, GRAPHICS};
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    let (graphics, compute, computed) = (new_queue(), new_queue(), new_fence());
    let submit = |waits: u64| {
        wait(graphics as This, computed as This, waits);
        lock(&queue(graphics as This).held).push(Held::Run(Vec::new(), Vec::new(), [0; 2]));
        show(graphics);
        std::mem::take(&mut *lock(&RAN))
    };
    crate::host::stand_in::in_the_air(&[(GRAPHICS, 10), (COMPUTE, 5)]);
    signal(compute as This, computed as This, 3);
    // Control: nobody has signalled 4, so there is nothing to go behind.
    assert_eq!(submit(4), [[0; 2]]);
    assert_eq!([Cut::FencePassed, Cut::FenceOrdered].map(counted), [1, 0]);
    assert_eq!(
        submit(3),
        [[10, 5]],
        "the card may run it ahead of the compute work it waits for"
    );
    assert_eq!([Cut::FencePassed, Cut::FenceOrdered].map(counted), [1, 1]);
    // With nothing behind the wait there is no order to keep: counted as passed.
    wait(graphics as This, computed as This, 3);
    show(graphics);
    assert_eq!([Cut::FencePassed, Cut::FenceOrdered].map(counted), [2, 1]);
    assert_eq!(crate::fence::value(computed as This), 0, "it has not landed");
    crate::host::stand_in::in_the_air(&[]);
    for q in [graphics, compute] {
        assert_eq!(release(q as This), 0);
    }
}

#[test]
fn a_present_may_wait_for_its_queues_waits() {
    if crate::host::test_card::apart_with(&[("JAXE_PRESENT_WAIT_MS", " 100 ")]) {
        return;
    }
    let _one = alone();
    static SOON_THERE: AtomicU64 = AtomicU64::new(0);
    static NEVER: AtomicU64 = AtomicU64::new(0);
    let (graphics, shown) = (new_queue(), new_fence());
    let at = || crate::fence::value(shown as This);
    stand_at(graphics, &SOON_THERE);
    signal(graphics as This, shown as This, 5);
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(5));
            SOON_THERE.store(1, Ordering::SeqCst);
        });
        show(graphics);
    });
    assert_eq!(at(), 5);
    assert_eq!([Cut::PresentHeld, Cut::ValuePassed].map(counted), [1, 0]);

    // One that never comes costs the time asked for and no more.
    stand_at(graphics, &NEVER);
    signal(graphics as This, shown as This, 6);
    let began = Instant::now();
    show(graphics);
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(100) && took < LONG, "{took:?}");
    assert_eq!(at(), 6);
    assert_eq!([Cut::PresentHeld, Cut::ValuePassed].map(counted), [2, 1]);

    // Control: a present with nothing held does not wait.
    let began = Instant::now();
    show(graphics);
    assert!(began.elapsed() < Duration::from_millis(100));
    assert_eq!(release(graphics as This), 0);
}

/// The title's own order behind its loading screen: a picture is due, its lists stand at the
/// gate word, and it is presented before the job that stores the word has had its turn.
#[test]
fn a_loading_picture_waits_for_its_gate_and_no_other_does() {
    use crate::host::test_card::apart_with;
    const SWITCH: &str = "JAXE_PRESENT_WAIT_MS";
    // (Empty: as without the switch.)
    if ["", "0"].map(|ms| apart_with(&[(SWITCH, ms)])) == [true; 2] {
        return;
    }
    let waits = std::env::var(SWITCH).unwrap().is_empty();
    let _one = alone();
    static GATES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
    let (graphics, shown) = (new_queue(), new_fence());
    let passed = || counted(Cut::ValuePassed);
    // The gate's job comes so many ms late. Whether the picture ran ahead of it.
    let ahead = |gate: &'static AtomicU64, picture: u64, late: u64| {
        let before = passed();
        stand_at(graphics, gate);
        signal(graphics as This, shown as This, picture);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(late));
                gate.store(1, Ordering::SeqCst);
            });
            show(graphics);
        });
        assert_eq!(crate::fence::value(shown as This), picture, "presented either way");
        passed() != before
    };
    assert!(ahead(&GATES[0], 1, 200), "the control: a picture of play does not wait");
    // (On a busy PC the job can be later than the wait is long, or the present later than the job.)
    static MORE: [AtomicU64; 20] = [const { AtomicU64::new(0) }; 20];
    let (goes, late) = if waits { (20, 3) } else { (2, 200) };
    let met = MORE[..goes].iter().enumerate().any(|(i, gate)| {
        assert!(crate::frame::picture_due(&mut None), "nothing holds it");
        !ahead(gate, 2 + i as u64, late)
    });
    assert_eq!(met, waits, "a loading picture ran ahead of its gate");

    // One that never comes: as long as the next picture is not due, and then as before.
    assert!(crate::frame::picture_due(&mut None));
    let (before, began) = (passed(), Instant::now());
    stand_at(graphics, &GATES[1]);
    show(graphics);
    assert_eq!(passed(), before + 1);
    assert!(!waits || began.elapsed() >= LOADING_WAIT);
    // The screen is gone: the world's pictures do not wait.
    std::thread::sleep(Duration::from_millis(150));
    assert!(!crate::frame::shows_loading());
    assert!(ahead(&GATES[2], 99, 200));
    assert_eq!(release(graphics as This), 0);
}

/// Graphics stands at a value the processor stores. Behind it graphics and compute follow one
/// another by their fences: only the value is passed.
#[test]
fn a_present_passes_one_wait_and_lets_what_ran_meet_the_next() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    static GATE: AtomicU64 = AtomicU64::new(0);
    let (graphics, compute) = (new_queue(), new_queue());
    let (drawn, computed, shown) = (new_fence(), new_fence(), new_fence());
    let at = |fence: usize| crate::fence::value(fence as This);
    let passed = || [Cut::ValuePassed, Cut::FencePassed, Cut::WaitGivenUp].map(counted);
    stand_at(graphics, &GATE);
    signal(graphics as This, drawn as This, 1);
    wait(compute as This, drawn as This, 1);
    signal(compute as This, computed as This, 1);
    wait(graphics as This, computed as This, 1);
    signal(graphics as This, shown as This, 1);
    show(graphics);
    assert_eq!((at(computed), at(shown)), (1, 1));
    assert_eq!(passed(), [1, 0, 0], "a wait was passed that what ran would have met");

    // Control: what nothing meets is passed as well, each on its own.
    wait(graphics as This, computed as This, 9);
    signal(graphics as This, shown as This, 2);
    stand_at(graphics, &GATE);
    signal(graphics as This, shown as This, 3);
    show(graphics);
    assert_eq!(at(shown), 3);
    assert_eq!(passed(), [2, 1, 0]);
    for q in [graphics, compute] {
        assert_eq!(release(q as This), 0);
    }
}

/// Compute stands at a value the processor stores, and graphics shows what compute makes.
#[test]
fn a_present_lets_on_the_queue_its_own_waits_for() {
    if crate::host::test_card::apart() {
        return;
    }
    let _one = alone();
    static GATE: AtomicU64 = AtomicU64::new(0);
    let [graphics, compute, copy, idle] = std::array::from_fn(|_| new_queue());
    let [copied, computed, shown, idled] = std::array::from_fn(|_| new_fence());
    let at = |fence: usize| crate::fence::value(fence as This);
    let counts = || [Cut::ValuePassed, Cut::FencePassed, Cut::WaitInTheWay, Cut::WaitGivenUp].map(counted);
    // The gate holds up copy, copy compute, and compute graphics.
    stand_at(copy, &GATE);
    signal(copy as This, copied as This, 1);
    wait(compute as This, copied as This, 1);
    signal(compute as This, computed as This, 1);
    wait(graphics as This, computed as This, 1);
    signal(graphics as This, shown as This, 1);
    // Control: another queue at the same gate, which graphics does not wait for.
    stand_at(idle, &GATE);
    signal(idle as This, idled as This, 1);
    show(graphics);
    assert_eq!((at(copied), at(computed), at(shown)), (1, 1, 1), "the picture goes without their work");
    assert_eq!(at(idled), 0);
    assert_eq!(counts(), [1, 0, 1, 0]);

    // Two that wait for each other: the queue that presents runs on, once.
    wait(compute as This, shown as This, 2);
    signal(compute as This, computed as This, 2);
    wait(graphics as This, computed as This, 2);
    signal(graphics as This, shown as This, 2);
    show(graphics);
    assert_eq!((at(shown), at(computed)), (2, 2));
    assert_eq!(counts(), [1, 1, 1, 0]);
    GATE.store(1, Ordering::SeqCst);
    assert!(within(LONG, || at(idled) == 1));
    for q in [graphics, compute, copy, idle] {
        assert_eq!(release(q as This), 0);
    }
}
