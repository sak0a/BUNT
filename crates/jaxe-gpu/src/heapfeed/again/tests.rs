use std::cell::RefCell;

use super::*;
use crate::queues::{COMPUTE, GRAPHICS};

type Record = [u32; 5];

/// The title's memory of a frame heap with two buffers and the card's, and what the card has still to draw.
struct Machine {
    /// By buffer: where its bytes are on the card.
    card: RefCell<[Record; 2]>,
    /// Sent, oldest first: the queue, its fence behind it, and the buffer its draw reads.
    sent: RefCell<Vec<(usize, u64, usize)>>,
    reached: RefCell<[u64; 2]>,
    drawn: RefCell<Vec<Record>>,
    waits: RefCell<Vec<(usize, u64)>>,
}

/// What a frame draws by, and what the next has in the same place.
const RECORD: Record = [6, 120, 0, 0, 0];
const GEOMETRY: Record = [0xbf88_c693, 0x3cda_fd11, 228_063, 228_091, 9];

impl Machine {
    fn new() -> Self {
        Machine {
            card: RefCell::new([[0; 5]; 2]),
            sent: RefCell::default(),
            reached: RefCell::default(),
            drawn: RefCell::default(),
            waits: RefCell::default(),
        }
    }

    /// The card draws what was sent up to `value` of `queue`, by what its memory has now.
    fn draws(&self, queue: usize, value: u64) {
        self.sent.borrow_mut().retain(|&(q, v, buffer)| {
            let now = q == queue && v <= value;
            if now {
                self.drawn.borrow_mut().push(self.card.borrow()[buffer]);
            }
            !now
        });
        let reached = &mut self.reached.borrow_mut()[queue];
        *reached = value.max(*reached);
    }

    fn turn(&self, buffer: usize) {
        if on() {
            turned_on(&[(1, base(buffer))], self);
        }
    }

    /// A list of the frame in `buffer`, recorded and not sent.
    fn list(&self) -> Recorded {
        let list = Recorded::default();
        list.note();
        list.end();
        list
    }

    fn send(&self, list: &Recorded, queue: usize, value: u64, buffer: usize) {
        self.sent.borrow_mut().push((queue, value, buffer));
        sent([list].into_iter(), queue, value);
    }
}

fn base(buffer: usize) -> usize {
    0x10_0000 * (buffer + 1)
}

impl Card for Machine {
    fn reached(&self) -> [u64; 2] {
        *self.reached.borrow()
    }

    fn wait(&self, queue: usize, value: u64, _: Duration) {
        self.waits.borrow_mut().push((queue, value));
        self.draws(queue, value);
    }
}

/// The heaps turn twice for each frame, as while a save loads, and the card is a frame behind.
fn drawn_at_a_load() -> (Vec<Record>, Vec<(usize, u64)>) {
    let m = Machine::new();
    for frame in 1..=6 {
        m.turn(0);
        m.turn(1);
        frame_begins();
        // The frame's memory, told as it is filled.
        m.card.borrow_mut()[1] = if frame % 2 == 1 { RECORD } else { GEOMETRY };
        m.send(&m.list(), GRAPHICS, frame, 1);
        // The title's own wait: for the frame before.
        m.draws(GRAPHICS, frame - 1);
    }
    m.draws(GRAPHICS, 6);
    (m.drawn.into_inner(), m.waits.into_inner())
}

#[test]
fn a_buffer_that_comes_back_in_the_next_frame_is_read_before_it_is_filled() {
    if crate::host::test_card::apart() {
        return;
    }
    let (drawn, waits) = drawn_at_a_load();
    assert_eq!(drawn, [RECORD, GEOMETRY, RECORD, GEOMETRY, RECORD, GEOMETRY], "each frame by its own");
    assert_eq!(waits, [1, 2, 3, 4, 5].map(|value| (GRAPHICS, value)));
    let n = |at: usize| COUNTS[at].load(Relaxed);
    assert_eq!((n(WAITS), n(WAITS_IN_ORDER), n(UNSENT_WAITS), n(IN_TIME_NOT)), (5, 0, 0, 0));
}

/// The fault itself: the card draws a frame by what the next has written in its place.
#[test]
fn with_the_wait_off_a_frame_is_drawn_by_the_next_ones_bytes() {
    if crate::host::test_card::apart_with(&[("JAXE_BUFFER_AGAIN", "0")]) {
        return;
    }
    let (drawn, waits) = drawn_at_a_load();
    assert_eq!(drawn, [GEOMETRY, RECORD, GEOMETRY, RECORD, GEOMETRY, GEOMETRY]);
    assert_eq!(waits, []);
}

/// One turn a frame, two buffers and three, the card always with the last frame still to do, and some
/// of a frame on the compute queue.
#[test]
fn in_play_no_turn_waits() {
    if crate::host::test_card::apart() {
        return;
    }
    let m = Machine::new();
    for frame in 1..=200 {
        turned_on(&[(1, base(frame % 2)), (2, base(10 + frame % 3)), (5, base(20 + frame % 2))], &m);
        frame_begins();
        let value = frame as u64;
        let (drawing, computing) = (m.list(), m.list());
        m.send(&drawing, GRAPHICS, value, frame % 2);
        m.send(&computing, COMPUTE, value, frame % 2);
        // A list that is recorded and thrown away, and one that is kept for ever.
        m.list().clear();
        std::mem::forget(m.list());
        for queue in [GRAPHICS, COMPUTE] {
            m.draws(queue, value - 1);
        }
    }
    assert_eq!(*m.waits.borrow(), []);
    let n: [u64; 14] = std::array::from_fn(|i| COUNTS[i].load(Relaxed));
    assert_eq!((n[TURNED], n[1..].iter().sum::<u64>()), (200, 0), "{n:?}");
    // If the card is two frames behind all the same, it is waited for, and for no more than that.
    turned_on(&[(1, base(1))], &m);
    frame_begins();
    m.send(&m.list(), GRAPHICS, 201, 1);
    for queue in [GRAPHICS, COMPUTE] {
        m.draws(queue, 200);
    }
    turned_on(&[(1, base(0))], &m);
    assert_eq!(*m.waits.borrow(), []);
    frame_begins();
    m.send(&m.list(), GRAPHICS, 202, 0);
    turned_on(&[(1, base(1))], &m);
    assert_eq!(*m.waits.borrow(), [(GRAPHICS, 201)]);
    assert_eq!(COUNTS[WAITS_IN_ORDER].load(Relaxed), 1);
}

/// Lists of the frame before that the title still has: waited for while they come, and no longer than
/// the limit if they do not.
#[test]
fn a_list_not_sent_yet_is_waited_for_within_a_limit() {
    if crate::host::test_card::apart() {
        return;
    }
    let m = Machine::new();
    m.turn(0);
    frame_begins();
    let late = m.list();
    std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            sent([&late].into_iter(), COMPUTE, 7);
        });
        // The same buffer, and nobody has turned to another.
        m.turn(0);
    });
    assert_eq!(*m.waits.borrow(), [(COMPUTE, 7)]);
    let n = |at: usize| COUNTS[at].load(Relaxed);
    assert_eq!((n(AGAIN + 1), n(WAITS), n(UNSENT_WAITS), n(IN_TIME_NOT)), (1, 1, 1, 0));
    // One that never comes: this turn stands a little, and where the next has one too, less than that.
    let never = [m.list(), m.list()];
    let stood = || {
        let began = Instant::now();
        m.turn(0);
        began.elapsed()
    };
    let first = stood();
    assert!((UNSENT..UNSENT + SENT).contains(&first), "{first:?}");
    assert_eq!((n(WAITS), n(UNSENT_WAITS), n(IN_TIME_NOT)), (2, 2, 1));
    never[1].clear();
    never[1].note();
    let second = stood();
    assert!((UNSENT_AGAIN..UNSENT).contains(&second), "{second:?}");
    assert_eq!((n(WAITS), n(UNSENT_WAITS), n(IN_TIME_NOT)), (3, 3, 2));
    // Thrown away, it is not waited for.
    drop(m.list());
    m.turn(0);
    assert_eq!(n(WAITS), 3);
}

/// Which lists a turn is for. (The first turn is the second: there is a time before it.)
#[test]
fn the_readers_of_a_buffer_are_told_by_turns_and_frames() {
    let of = |turns: &[(u64, usize, u64)]| {
        let mut given = Vec::new();
        turns.iter().map(|&(turn, buffer, frames)| readers(&mut given, &[(1, base(buffer))], turn, frames)).collect::<Vec<_>>()
    };
    let again = |from, to, buffer| Some(Readers { turns: [from, to], again: Some((1, base(buffer))) });
    let in_order = |from, to| Some(Readers { turns: [from, to], again: None });
    // One turn a frame.
    assert_eq!(of(&[(2, 0, 1), (3, 1, 2), (4, 0, 3), (5, 1, 4)]), [None, None, in_order(2, 2), in_order(3, 3)]);
    // Two a frame, as at a load: whichever of them the frame is in.
    assert_eq!(of(&[(2, 0, 5), (3, 1, 5), (4, 0, 6), (5, 1, 6)]), [None, None, again(2, 3, 0), again(3, 4, 1)]);
    // No other buffer. And with no count of frames that alone is known.
    assert_eq!(of(&[(2, 0, 1), (3, 0, 2)]), [None, again(2, 2, 0)]);
    assert_eq!(of(&[(2, 0, 0), (3, 1, 0), (4, 0, 0), (5, 0, 0)]), [None, None, in_order(2, 2), again(4, 4, 0)]);
    // After long away.
    assert_eq!(of(&[(2, 0, 1), (90, 0, 90)]), [None, in_order(75, 88)]);
}

/// A run with many loads: each has its first line, and no long wait goes unsaid for the short ones before it.
#[test]
fn a_load_has_its_line_and_so_has_every_long_wait() {
    let (began, mut said) = (Instant::now(), Said { lines: 0, last: None });
    let at = |ms: u64| began + Duration::from_millis(ms);
    for load in 0..20 {
        let from = load * 60_000;
        let lines = (0..40).filter(|n| said.says(at(from + n * 25), 4_000, false)).count();
        assert_eq!(lines, 1, "load {load}");
        assert!(said.says(at(from + 1_100), 60_000, false), "one that can be seen");
        assert!(said.says(at(from + 1_200), 900, true), "one given up");
    }
    // And there is an end to it.
    assert_eq!((0..1_000).filter(|n| said.says(at(2_000_000 + n), 9_000, false)).count(), 400 - 60);
}

mod on_a_device {
    use super::*;
    use crate::barriers::{Wait, wait};
    use crate::host::host;
    use crate::hostmem::Pool;

    /// What a list copies out of the card's memory, where the same buffer is filled again while the
    /// card has not come to the list. `waits`: with the wait at the turn.
    fn read(waits: bool) -> Record {
        let host = host().unwrap();
        let (memory, data) = host.upload_buffer(Pool::Upload, 64).unwrap();
        let back = host.read_back_buffer(Pool::ReadBack, 64).unwrap();
        // SAFETY: a mapping of 64 bytes, which the list below alone reads.
        let fill = |record: Record| unsafe { data.cast::<Record>().write_volatile(record) };
        turned(&[(1, base(7))]);
        frame_begins();
        fill(RECORD);
        let list = host.new_list().unwrap();
        list.recorded.note();
        wait(&list, Wait::CopyBefore);
        // SAFETY: an open list and live buffers.
        unsafe { list.list.CopyBufferRegion(&back, 0, &memory, 0, 20) };
        list.note_gpu_work();
        list.close();
        let held = host.hold(GRAPHICS);
        host.execute_late(vec![crate::list::Detached::of(list)], vec![0], GRAPHICS, [0; 2]);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(60));
                // SAFETY: the fence `hold` made.
                unsafe { held.Signal(1) }.unwrap();
            });
            if waits {
                turned(&[(1, base(7))]);
            }
            fill(GEOMETRY);
        });
        crate::host::settle_now(10);
        let mut out = std::ptr::null_mut();
        // SAFETY: a mapping of 64 bytes, which the card has written.
        unsafe {
            back.Map(0, None, Some(&mut out)).unwrap();
            let record = out.cast::<Record>().read_volatile();
            back.Unmap(0, None);
            record
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_list_the_card_has_not_come_to_reads_what_it_was_sent_to_read() {
        assert_eq!(read(false), GEOMETRY, "the fault");
        assert_eq!(read(true), RECORD);
    }
}
