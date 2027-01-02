//! The order [`send`] gives a buffer's tiles against the lists in the air, seen from queues
//! that write down what they are told (`crate::host::stand_in`).

use super::lock_tests::sparse;
use super::*;
use crate::heaps::stand_in::Bench;
use crate::host::stand_in::{COPY, Played, behind, line_locked, queue_of, tiles_of, waits};
use crate::host::test_card::apart_with;
use crate::queues::{COMPUTE, GRAPHICS};

const ON_COPY: &[(&str, &str)] = &[("BUNT_COPY_QUEUE_TILES", "1"), ("BUNT_COPY_WRITER_DEDUP", "1")];
const ON_GRAPHICS: &[(&str, &str)] = &[("BUNT_COPY_QUEUE_TILES", "0")];

/// Calls of the queues with [`SPARSE`] locked.
static LOCKED: AtomicU64 = AtomicU64::new(0);

fn called() {
    if SPARSE.try_lock().is_err() {
        LOCKED.fetch_add(1, Ordering::Relaxed);
    }
}

/// The queues, and the device the pieces' heaps come from.
struct Card {
    at: Played,
    bench: Bench,
}

impl Card {
    fn new() -> Self {
        let bench = Bench::new();
        LOCKED.store(0, Ordering::Relaxed);
        Self { at: Played::new(bench.device.clone(), false, called), bench }
    }

    /// The same card with queues that were told nothing yet, the buffers that ended gone.
    fn afresh(&mut self) {
        self.send(false);
        self.at = Played::new(self.bench.device.clone(), false, called);
    }

    /// Tile `tile` of `buffer`, mapped by the next [`Card::send`].
    fn take(&self, buffer: &Arc<Sparse>, tile: u64) -> Span {
        buffer.span_on(&self.bench.device, tile * TILE, TILE).unwrap()
    }

    /// [`send`] with room on the card, or `short` of it and every idle chunk past its time.
    fn send(&self, short: bool) {
        let now = crate::host::now_us() + if short { 600_000_000 } else { 0 };
        if short {
            LOOK_AT.store(0, Ordering::Relaxed);
        }
        send_at(&self.at.host, now, || Some(if short { 0 } else { u64::MAX }));
    }

    /// The place in the log of the one tile mapped last.
    fn map(&self, buffer: &Arc<Sparse>, tile: u64) -> (usize, Span) {
        let before = tiles_of(buffer.resource(), true).len();
        let span = self.take(buffer, tile);
        self.send(false);
        let maps = tiles_of(buffer.resource(), true);
        assert_eq!(maps.len(), before + 1);
        (maps[before], span)
    }
}

fn unlocked() {
    assert_eq!((LOCKED.load(Ordering::Relaxed), line_locked()), (0, 0), "a queue called with a lock held");
}

/// D3D12 takes one queue at a time that writes a buffer or edits its tiles, whichever of them
/// (debug layer, message 1047).
#[test]
fn a_tile_is_mapped_behind_the_lists_in_the_air_that_write_its_buffer() {
    if apart_with(ON_COPY) {
        return;
    }
    let mut card = Card::new();
    for writers in [&[GRAPHICS][..], &[COMPUTE], &[GRAPHICS, COMPUTE]] {
        card.afresh();
        let (buffer, other) = (sparse(Class::Geometry, 4, TILE), sparse(Class::Geometry, 4, TILE));
        let (_, _written) = card.map(&buffer, 1);
        let lists: Vec<usize> = writers.iter().map(|&q| card.at.run(q, &[buffer.resource()])).collect();
        // Later work beside it is not waited for.
        for queue in [GRAPHICS, COMPUTE] {
            card.at.run(queue, &[other.resource()]);
        }
        let (map, _taken) = card.map(&buffer, 0);
        assert_eq!(queue_of(map), COPY);
        for (&list, queue) in lists.iter().zip(writers) {
            assert!(behind(map, list), "mapped beside a write of queue {queue} to the buffer");
        }
        let asked: Vec<(usize, u64)> = writers.iter().map(|&q| (q, 1)).collect();
        assert_eq!(waits(COPY), asked, "behind the lists that write it, and those only");
        // The bytes that follow into the tile ask for nothing more.
        card.at.upload(buffer.resource());
        assert_eq!(waits(COPY), asked);
    }
    unlocked();
}

/// Submissions that each map a tile beside work of both queues, as a drive's.
struct Drive {
    card: Card,
    buffer: Arc<Sparse>,
    other: Arc<Sparse>,
    /// Ray tracing's.
    rays: Arc<Sparse>,
    spans: Vec<Span>,
}

impl Drive {
    fn new() -> Self {
        Self {
            card: Card::new(),
            buffer: sparse(Class::Geometry, 400, TILE),
            other: sparse(Class::Geometry, 1, TILE),
            rays: sparse(Class::Structures, 400, TILE),
            spans: Vec::new(),
        }
    }

    /// One for each of `tiles`; the lists of the `writers`, each a queue and a tile, write the
    /// buffer mapped.
    fn on(&mut self, tiles: std::ops::Range<u64>, writers: &[(usize, u64)]) {
        for tile in tiles {
            for queue in [GRAPHICS, COMPUTE] {
                let written = if writers.contains(&(queue, tile)) { &self.buffer } else { &self.other };
                self.card.at.run(queue, &[written.resource()]);
            }
            self.spans.push(self.card.take(&self.buffer, tile));
            self.spans.push(self.card.take(&self.rays, tile));
            self.card.send(false);
        }
    }
}

#[test]
fn a_write_in_the_air_is_waited_for_once_however_many_tiles_are_mapped() {
    if apart_with(ON_COPY) {
        return;
    }
    let mut drive = Drive::new();
    drive.on(0..100, &[(GRAPHICS, 25), (COMPUTE, 50)]);
    assert_eq!(waits(COPY), [(GRAPHICS, 26), (COMPUTE, 51)]);
    // Ray tracing's tiles, mapped on the graphics queue with each, are no reason for it to wait.
    assert_eq!(waits(GRAPHICS).iter().filter(|w| w.0 == COMPUTE).count(), 0);
    unlocked();
}

#[test]
fn mappings_wait_for_no_list_that_leaves_their_buffer_alone() {
    if apart_with(ON_COPY) {
        return;
    }
    let mut drive = Drive::new();
    drive.on(0..200, &[]);
    assert_eq!(waits(COPY), [], "a wait with no write of the buffer in the air");
    // One that wrote it and has run, though nothing took it off the line yet.
    drive.card.at.run(COMPUTE, &[drive.buffer.resource()]);
    drive.card.at.finish();
    drive.on(200..400, &[]);
    assert_eq!(waits(COPY), [], "a wait for a write that has run");
    let Drive { buffer, rays, .. } = &drive;
    let maps = tiles_of(buffer.resource(), true);
    assert_eq!((maps.len(), tiles_of(rays.resource(), true).len()), (400, 400));
    assert!(maps.iter().all(|&m| queue_of(m) == COPY));
    // Ray tracing's are mapped where they were, behind the graphics lists alone.
    assert!(tiles_of(rays.resource(), true).iter().all(|&m| queue_of(m) == GRAPHICS));
    assert_eq!(waits(GRAPHICS).iter().filter(|w| w.0 == COMPUTE).count(), 0);
    unlocked();
}

/// A tile goes behind everything in the air, and what runs next goes behind that: its memory is
/// given back when a submission sent then has ended.
#[test]
fn a_tile_is_taken_out_between_the_lists_before_and_after() {
    if apart_with(ON_COPY) {
        return;
    }
    let card = Card::new();
    let (buffer, other) = (sparse(Class::Geometry, 4, TILE), sparse(Class::Geometry, 1, TILE));
    let (_, idle) = card.map(&buffer, 0);
    let before = [GRAPHICS, COMPUTE].map(|q| card.at.run(q, &[other.resource()]));
    drop(idle);
    let _taken = card.take(&buffer, 1);
    card.send(true);
    let gone = tiles_of(buffer.resource(), false);
    let maps = tiles_of(buffer.resource(), true);
    assert_eq!((gone.len(), maps.len()), (1, 2));
    assert_eq!((queue_of(gone[0]), queue_of(maps[1])), (COPY, COPY));
    let after = [GRAPHICS, COMPUTE].map(|q| card.at.run(q, &[]));
    for (b, a) in before.into_iter().zip(after) {
        assert!(behind(gone[0], b) && behind(maps[1], b));
        assert!(behind(a, gone[0]) && behind(a, maps[1]));
    }
    unlocked();
}

/// With `BUNT_COPY_QUEUE_TILES=0` the graphics queue edits the tiles.
#[test]
fn on_the_graphics_queue_a_tile_is_mapped_behind_compute_writes_of_its_buffer() {
    if apart_with(ON_GRAPHICS) {
        return;
    }
    let mut card = Card::new();
    for writer in [GRAPHICS, COMPUTE] {
        card.afresh();
        let (buffer, other) = (sparse(Class::Geometry, 4, TILE), sparse(Class::Geometry, 1, TILE));
        card.at.run(COMPUTE, &[other.resource()]);
        let (map, _first) = card.map(&buffer, 0);
        assert_eq!(queue_of(map), GRAPHICS);
        assert_eq!(waits(GRAPHICS), [], "a wait with no write of the buffer in the air");
        let list = card.at.run(writer, &[buffer.resource()]);
        let (map, _second) = card.map(&buffer, 1);
        assert_eq!(queue_of(map), GRAPHICS);
        assert!(behind(map, list), "mapped beside a write of queue {writer} to the buffer");
        assert_eq!(waits(COPY), []);
    }
    unlocked();
}
