//! What [`apart`] changes and what it does not. The real makings, ends, fills and submissions run
//! on a driver and queues that stand in for the host's (`crate::heaps::stand_in`,
//! `crate::host::stand_in`), each test in a process of its own. A card beside them does what the
//! queues are told: it has memory where a tile is mapped, and takes the copies in their order.

use super::*;
use crate::heaps::stand_in::{Bench, GONE, MADE, RESERVED, next};
use crate::host::stand_in::{install_on, tiles_since};
use crate::host::submission_for_test;
use crate::host::test_card::{apart_log, apart_with};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{RecvTimeoutError, channel, sync_channel};
use std::time::Duration;
use windows::Win32::Foundation::{E_OUTOFMEMORY, S_OK};

/// The title's memory: blocks of 2 MiB. A buffer object lies in one.
const BLOCK: usize = 2 << 20;
const BLOCKS: usize = 48;
/// Where the pieces' addresses begin. Nothing reads or writes there.
const BASE: u64 = 0x10_0000_0000;
/// 64 KiB tiles in a chunk.
const TILES: u32 = (CHUNK >> 16) as u32;
/// The class of the title's vertex copies here.
const COPY_CLASS: usize = 0x77;

/// Upload memory for [`make_upload`] where a test has its own: by buffer, where its bytes are.
static UPLOADS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

pub(super) fn upload_memory(want: &Want) -> Option<Made> {
    let mut all = UPLOADS.lock().unwrap();
    let all = all.as_mut()?;
    let len = match want {
        Want::Own(len) => *len,
        Want::Upload => UPLOAD,
    };
    let data = Vec::leak(vec![0u8; len as usize]).as_mut_ptr();
    let buffer = crate::heaps::stand_in::buffer();
    all.insert(buffer.as_raw() as usize, data as usize);
    Some(match want {
        Want::Own(_) => Made::Own(buffer, data),
        Want::Upload => Made::Upload(Upload { buffer, data, used: 0 }),
    })
}

/// The bytes a copy carries.
fn carried(c: &crate::host::CopyUp) -> &'static [u8] {
    let data = UPLOADS.lock().unwrap().as_ref().unwrap()[&(c.from.as_raw() as usize)] + c.offset as usize;
    // SAFETY: a part of the upload memory above, which is never freed. Who filled it queued the
    // copy after that.
    unsafe { std::slice::from_raw_parts(data as *const u8, c.len as usize) }
}

#[derive(Default)]
struct Card {
    /// By the order they are first seen.
    buffers: Vec<usize>,
    /// The memory of a buffer's chunk.
    chunks: HashMap<(usize, u32), Vec<u8>>,
    /// Bytes for a chunk without memory: of a piece that ended before its copy was sent. The card
    /// drops them (`crate::sparse`). A live piece's would be missed below.
    lost: u64,
    /// The end of the queues' log it knows.
    seen: usize,
}

impl Card {
    fn number(&mut self, buffer: usize) -> usize {
        self.buffers.iter().position(|&b| b == buffer).unwrap_or_else(|| {
            self.buffers.push(buffer);
            self.buffers.len() - 1
        })
    }

    /// One submission: what the queues are told from [`take`] to its lists, as `Host::pieces_send`
    /// has it. In words, for the drives to be compared.
    fn submit(&mut self) -> String {
        submission_for_test(true);
        let mut said = String::from("submitted");
        let copies = take();
        if copies.is_empty() {
            return said + " nothing";
        }
        let host = crate::host::host().unwrap();
        crate::sparse::send_at(host, crate::host::now_us(), || Some(u64::MAX));
        let (tiles, end) = tiles_since(self.seen);
        self.seen = end;
        let mut tiles: Vec<_> = tiles.into_iter().map(|(b, tile, mapped)| (self.number(b), tile / TILES, mapped)).collect();
        // (Several buffers' in one go have no order: the call before the copies has them all.)
        tiles.sort_unstable();
        for (buffer, chunk, mapped) in tiles {
            let _ = write!(said, " {}{buffer}.{chunk}", if mapped { '+' } else { '-' });
            if mapped {
                self.chunks.insert((buffer, chunk), vec![0; CHUNK as usize]);
            } else {
                self.chunks.remove(&(buffer, chunk));
            }
        }
        for c in &copies {
            let to = self.number(c.to.as_raw() as usize);
            let bytes = carried(c);
            let _ = write!(said, " {to}@{:#x}+{:#x}={:02x}{:02x}", c.at, c.len, bytes[0], bytes[bytes.len() - 1]);
            self.write(to, c.at, bytes);
        }
        said
    }

    fn write(&mut self, buffer: usize, mut at: u64, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let (chunk, from) = ((at / CHUNK) as u32, (at % CHUNK) as usize);
            let n = bytes.len().min(CHUNK as usize - from);
            match self.chunks.get_mut(&(buffer, chunk)) {
                Some(memory) => memory[from..from + n].copy_from_slice(&bytes[..n]),
                None => self.lost += n as u64,
            }
            (at, bytes) = (at + n as u64, &bytes[n..]);
        }
    }

    /// Every live piece has the bytes of its system copy on the card, and no two share any.
    fn holds_what_the_title_has(&mut self) -> usize {
        let g = state();
        let s = g.as_ref().unwrap();
        let mut end = 0;
        for (&address, p) in &s.pieces {
            assert!(address >= end, "two pieces share bytes");
            end = address + p.len;
            let buffer = s.buffers[&p.slot].resource.as_raw() as usize;
            let number = self.number(buffer);
            for (chunk, part) in chunks_of(p.offset, p.used) {
                let on_card = &self.chunks[&(number, chunk)][(p.offset as usize + part.start) % CHUNK as usize..];
                // SAFETY: the title's memory of the test, which nobody writes now.
                let title = unsafe { std::slice::from_raw_parts((p.system + part.start) as *const u8, part.len()) };
                assert!(on_card[..part.len()] == *title, "other bytes at {address:#x}, {}+{:#x}", p.system, p.used);
            }
        }
        s.pieces.len()
    }
}

/// The parts of `len` bytes at `offset`, by the chunk each lies in.
fn chunks_of(offset: u64, len: usize) -> Vec<(u32, std::ops::Range<usize>)> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < len {
        let at = offset + from as u64;
        let n = ((CHUNK - at % CHUNK) as usize).min(len - from);
        out.push(((at / CHUNK) as u32, from..from + n));
        from += n;
    }
    out
}

/// The title's side: its memory and buffer objects.
struct Title {
    arena: usize,
    _bench: Bench,
}

impl Title {
    fn start() -> Title {
        let bench = Bench::new();
        RESERVED.store(0, Relaxed);
        install_on(bench.device.clone());
        crate::sparse::tier_for_test(2);
        *UPLOADS.lock().unwrap() = Some(HashMap::new());
        let arena = Vec::leak(vec![0u8; (BLOCKS + 1) * BLOCK]).as_mut_ptr() as usize;
        let arena = arena.next_multiple_of(1 << 16);
        crate::pager::arena_for_test(arena, BLOCKS * BLOCK);
        open(BASE as usize, 4 * LARGE as usize);
        classes(1, COPY_CLASS);
        Title { arena, _bench: bench }
    }

    fn block(&self, i: usize) -> usize {
        self.arena + i * BLOCK
    }

    /// The title writes `len` bytes at `at`.
    fn write(&self, at: usize, len: usize, byte: u8) {
        // SAFETY: inside the arena, in a block only the caller uses.
        unsafe { std::ptr::write_bytes(at as *mut u8, byte, len) };
    }
}

/// Numbers by lot, the same in every run.
struct Lot(u64);

impl Lot {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((self.0 >> 33) as usize) % below
    }

    /// From some bytes to half a block, the small ones often.
    fn len(&mut self) -> usize {
        let most = 300usize << self.next(16);
        1 + self.next(most.min(BLOCK / 2 - 1))
    }
}

/// What the title's loading and the submissions do, by lot, and what the card is told of it.
fn drive(steps: usize) -> String {
    let title = Title::start();
    let (mut card, mut lot, mut said) = (Card::default(), Lot(7), String::new());
    // In each block: the object and its bytes.
    let mut objects: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); BLOCKS];
    let (mut made, mut object) = (0, 0x5000_0000);
    for step in 0..steps {
        let i = lot.next(BLOCKS);
        let at = title.block(i);
        match lot.next(12) {
            0..=4 => {
                // A block is written anew only with no object in it. A second object may lie over the same bytes.
                if objects[i].is_empty() {
                    title.write(at, BLOCK, step as u8);
                }
                object += 0x40;
                let (from, len) = (at + 16 * lot.next(BLOCK / 64), lot.len());
                let class = if lot.next(3) == 0 { COPY_CLASS } else { 1 };
                let address = make(object, class, from, len, 1).expect("the card has room");
                let _ = writeln!(said, "made {len:#x} at {:#x}", address - BASE);
                objects[i].push((object, from, len));
                made += 1;
            }
            5 => {
                // Made again with no end between.
                if let Some(&(object, from, len)) = objects[i].last() {
                    let address = make(object, 1, from, len, 1).unwrap();
                    let _ = writeln!(said, "again at {:#x}", address - BASE);
                }
            }
            6 => {
                if let Some((object, from, _)) = objects[i].pop() {
                    ended(object, from);
                }
            }
            7 => {
                released(at, BLOCK);
                objects[i].clear();
            }
            8 => {
                if let &[(_, from, len)] = &objects[i][..] {
                    title.write(from, len, !(step as u8));
                    filled(from, len);
                }
            }
            9 | 10 => {
                let _ = writeln!(said, "{}", card.submit());
            }
            _ => submission_for_test(false),
        }
    }
    let _ = writeln!(said, "{}", card.submit());
    let live = card.holds_what_the_title_has();
    let (heaps, buffers) = (MADE.load(Relaxed), RESERVED.load(Relaxed));
    let _ = writeln!(said, "in all {made} made, {live} live, {heaps} heaps, {buffers} buffers, {} bytes dropped", card.lost);
    said
}

/// Of a process's log what [`drive`] says.
fn told(log: &str) -> Vec<&str> {
    let begin = log.find("drive begins").expect("a drive");
    let end = log.find("drive ends").expect("its end");
    log[begin..end].lines().collect()
}

/// The title gets the same addresses in the same order, the queues the same mappings and copies in
/// each submission, and as many heaps are made, with the driver beside the table's lock and under it.
#[test]
fn the_card_is_told_the_same_in_the_same_order() {
    for queue in ["1", "0"] {
        let run = |apart| apart_log(&[("JAXE_PIECES_APART", apart), ("JAXE_PIECES_QUEUE", queue)]);
        let Some(under) = run("0") else {
            assert_eq!(super::apart(), std::env::var("JAXE_PIECES_APART").unwrap() == "1");
            eprintln!("drive begins\n{}drive ends", drive(6000));
            return;
        };
        let beside = run("1").unwrap();
        let (under, beside) = (told(&under), told(&beside));
        let differs = under.iter().zip(&beside).position(|(a, b)| a != b);
        assert_eq!(differs.map(|i| (i, under[i], beside[i])), None);
        assert_eq!(under.len(), beside.len());
        // It is a drive that has all of it: heaps made in it, submissions with several copies, fills.
        let last = *under.last().unwrap();
        assert!(last.contains(" made, ") && !last.contains(" 0 live") && !last.contains(" 1 heaps"), "{last}");
        assert!(under.iter().filter(|l| l.starts_with("submitted ") && l.contains('+')).count() > 300, "{last}");
    }
}

/// While the driver makes memory for one piece, all others get their answers beside it, and with
/// the switch off they do not. A second making waits in both cases, and then needs no heap of its own.
#[test]
fn nobody_waits_for_the_driver_at_the_table() {
    for apart in ["1", "0"] {
        if !apart_with(&[("JAXE_PIECES_APART", apart), ("JAXE_PIECES_QUEUE", "1")]) {
            stands();
            return;
        }
    }
}

fn stands() {
    let title = Title::start();
    let mut card = Card::default();
    let whole = |i: usize| (0x100 + i, title.block(i));
    for i in 0..4 {
        title.write(title.block(i), BLOCK, i as u8 + 1);
    }
    // One heap of 8 MiB has two chunks. These four lie in the first.
    let addresses: Vec<u64> = (0..4).map(|i| make(whole(i).0, 1, whole(i).1, 1000, 1).unwrap()).collect();
    card.submit();
    submission_for_test(false);
    assert_eq!(MADE.load(Relaxed), 1);
    // Five of 2 MiB more fill it and need a second one.
    for i in 10..15 {
        make(whole(i).0, 1, whole(i).1, BLOCK, 1).unwrap();
    }
    let before = MADE.load(Relaxed);
    let (begun, begins) = channel();
    let (go, goes) = channel::<()>();
    let hold = move || {
        begun.send(()).unwrap();
        // (By itself where a check fails, or the test would not end.)
        let _ = goes.recv_timeout(Duration::from_secs(40));
        S_OK
    };
    next(hold);
    std::thread::scope(|s| {
        // Makings until one of them has the driver make a heap.
        let maker = s.spawn(|| {
            for i in 15..40 {
                if MADE.load(Relaxed) != before {
                    break;
                }
                make(whole(i).0, 1, whole(i).1, BLOCK, 1).unwrap();
            }
        });
        begins.recv_timeout(Duration::from_secs(20)).expect("no heap was asked for");
        let (say, said) = sync_channel(16);
        let asks = s.spawn(|| {
            let say = say;
            assert_eq!(readable(addresses[0] + 8, 4, Reader::Fill), whole(0).1 as u64 + 8);
            say.send("a read").unwrap();
            assert_eq!(system(addresses[1]), Some(whole(1).1 as u64));
            say.send("its memory").unwrap();
            gpu_written(addresses[1], 4);
            say.send("a shader's write").unwrap();
            ended(whole(2).0, whole(2).1);
            say.send("an end").unwrap();
            released(whole(3).1, BLOCK);
            say.send("memory taken back").unwrap();
            filled(whole(0).1, 1000);
            say.send("a fill").unwrap();
        });
        let other = s.spawn(|| make(0x900, 1, whole(47).1, 5000, 1).unwrap());
        let wait = Duration::from_secs(if super::apart() { 20 } else { 1 });
        let mut answered = Vec::new();
        while answered.len() < 6 {
            match said.recv_timeout(wait) {
                Ok(what) => answered.push(what),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let all = ["a read", "its memory", "a shader's write", "an end", "memory taken back", "a fill"];
        assert_eq!(answered, if super::apart() { &all[..] } else { &[] });
        // The submission goes in both cases (`JAXE_PIECES_QUEUE`), and takes what is there.
        let _ = card.submit();
        assert!(!other.is_finished(), "two makings at once");
        go.send(()).unwrap();
        maker.join().unwrap();
        asks.join().unwrap();
        other.join().unwrap();
    });
    assert_eq!(MADE.load(Relaxed), before + 1, "one heap has room for both");
    let _ = card.submit();
    submission_for_test(false);
    let live = card.holds_what_the_title_has();
    // (All but the two that went.)
    assert_eq!(live, state().as_ref().unwrap().by_object.len());
    assert!(state().as_ref().unwrap().pieces.keys().all(|a| !addresses[2..].contains(a)));
}

/// Loaders, a submitting thread and one that asks, all at once, with a driver that takes its time:
/// in the end the card has every live piece's bytes, and what ended went back.
#[test]
fn loaders_at_once_leave_the_card_with_every_piece() {
    for apart in ["1", "0"] {
        if !apart_with(&[("JAXE_PIECES_APART", apart), ("JAXE_PIECES_QUEUE", "1")]) {
            all_at_once();
            return;
        }
    }
}

fn all_at_once() {
    const LOADERS: usize = 4;
    let title = Title::start();
    title._bench.driver(|| std::thread::sleep(Duration::from_micros(300)));
    let mut card = Card::default();
    /// Ends the thread that asks, also where a check fails.
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    let (stop, title) = (AtomicBool::new(false), &title);
    std::thread::scope(|s| {
        let end = Stop(&stop);
        let loaders: Vec<_> = (0..LOADERS)
            .map(|n| {
                s.spawn(move || {
                    let mut lot = Lot(1000 + n as u64);
                    let own = BLOCKS / LOADERS;
                    let mut live: Vec<Vec<usize>> = vec![Vec::new(); own];
                    for step in 0..400 {
                        let i = lot.next(own);
                        let at = title.block(n * own + i);
                        if live[i].is_empty() {
                            title.write(at, BLOCK, (step + n) as u8);
                        }
                        match lot.next(5) {
                            0..=2 => {
                                let object = 0x1000_0000 * (n + 1) + step * 0x40;
                                make(object, 1, at + 16 * lot.next(BLOCK / 64), lot.len(), 1).unwrap();
                                live[i].push(object);
                            }
                            3 => live[i].drain(..).for_each(|o| ended(o, at)),
                            _ => {
                                released(at, BLOCK);
                                live[i].clear();
                            }
                        }
                    }
                })
            })
            .collect();
        let asks = s.spawn(|| {
            let mut lot = Lot(5);
            while !stop.load(Relaxed) {
                let at = BASE + 256 * lot.next(1 << 16) as u64;
                let _ = (readable(at, 4, Reader::Fill), system(at));
                std::thread::yield_now();
            }
        });
        while !loaders.iter().all(std::thread::ScopedJoinHandle::is_finished) {
            card.submit();
            submission_for_test(false);
        }
        drop(end);
        loaders.into_iter().for_each(|l| l.join().unwrap());
        asks.join().unwrap();
    });
    card.submit();
    submission_for_test(false);
    assert!(card.holds_what_the_title_has() > 0);
    assert!(MADE.load(Relaxed) > 1);
    // All of it ends: no piece, no memory held, and no heap but the spare one.
    for i in 0..BLOCKS {
        released(title.block(i), BLOCK);
    }
    submission_for_test(true);
    submission_for_test(false);
    let _ = take();
    let g = state();
    let s = g.as_ref().unwrap();
    assert!(s.pieces.is_empty() && s.resting.is_empty() && s.by_object.is_empty() && s.by_system.is_empty());
    let free: Vec<_> = s.buffers.values().map(|b| b.free.clone().unwrap()).collect();
    assert!(free.iter().all(|f| *f == BTreeMap::from([(0, UNITS)])), "{free:?}");
}

/// Without memory for a chunk there is no piece, and its place is there for the next. So is the
/// address range of a buffer the card has no memory for.
#[test]
fn a_refused_making_leaves_nothing_behind() {
    for apart in ["1", "0"] {
        if !apart_with(&[("JAXE_PIECES_APART", apart), ("JAXE_PIECES_QUEUE", "1")]) {
            refused();
            return;
        }
    }
}

fn refused() {
    let title = Title::start();
    let at = title.block(0);
    title.write(at, BLOCK, 9);
    next(|| E_OUTOFMEMORY);
    assert_eq!(make(1, 1, at, 1000, 1), None);
    {
        let g = state();
        let s = g.as_ref().unwrap();
        assert!(s.pieces.is_empty() && s.by_object.is_empty() && s.by_system.is_empty());
        assert_eq!(s.buffers[&0].free, Some(BTreeMap::from([(0, UNITS)])));
    }
    // (The heaps' pool asks for none for a moment after that.)
    let until = std::time::Instant::now() + Duration::from_secs(20);
    let address = loop {
        if let Some(address) = make(1, 1, at, 1000, 1) {
            break address;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(address, BASE);
    // One that needs a buffer of its own, of two slots: refused, and the slots are free again.
    let (g, none) = room(state(), super::apart(), LARGE + 1);
    assert!(none.is_none());
    assert_eq!(g.as_ref().unwrap().taken.iter().filter(|&&t| t).count(), 1);
    drop(g);
    // The same given back whole where there was memory.
    let mut g = state();
    let s = g.as_mut().unwrap();
    let slot = s.take_slots(2).unwrap();
    let resource = crate::heaps::stand_in::buffer();
    s.install(slot, 2, LARGE + TAIL, false, MadeBuffer { resource: resource.clone(), sparse: None, mapped: None });
    assert!(answer(slot_address(slot) + LARGE).is_some());
    s.resting.push_back((0, Rest::Own(slot)));
    let gone = s.settle();
    assert_eq!((gone.len(), s.taken.iter().filter(|&&t| t).count()), (1, 1));
    drop(g);
    let held = crate::heaps::stand_in::holders(&resource);
    drop(gone);
    assert!(crate::heaps::stand_in::holders(&resource) < held && answer(slot_address(slot)).is_none());
}

/// An emptied heap goes back to the driver beside the table's lock too, by the thread that submits
/// and by one that makes.
#[test]
fn a_heap_goes_back_beside_the_table() {
    for apart in ["1", "0"] {
        if !apart_with(&[("JAXE_PIECES_APART", apart), ("JAXE_PIECES_QUEUE", "1")]) {
            goes_back();
            return;
        }
    }
}

/// Whether the table was free each time the driver was called.
static HELD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn goes_back() {
    let title = Title::start();
    title._bench.driver(|| {
        HELD[usize::from(STATE.try_lock().is_err())].fetch_add(1, Relaxed);
    });
    let calls = || HELD.each_ref().map(|n| n.swap(0, Relaxed));
    let mut blocks: Vec<usize> = (0..24).collect();
    for &i in &blocks {
        make(i + 1, 1, title.block(i), BLOCK, 1).unwrap();
    }
    let making = calls();
    assert!(making[0] + making[1] > 2, "{making:?}");
    // Not sent yet, so their chunks go back as they end, and the heaps with them.
    let by: [&dyn Fn(); 2] = [&|| drop(take()), &|| {
        make(99, 1, title.block(40), 300, 1).unwrap();
    }];
    let mut ending = [0; 2];
    for end in by {
        submission_for_test(true);
        for i in blocks.split_off(blocks.len() / 2) {
            released(title.block(i), BLOCK);
        }
        submission_for_test(false);
        let gone = GONE.load(Relaxed);
        end();
        assert!(GONE.load(Relaxed) > gone, "no heap went");
        let now = calls();
        ending = [ending[0] + now[0], ending[1] + now[1]];
    }
    let held = usize::from(!super::apart());
    assert_eq!((making[1 - held], ending[1 - held]), (0, 0), "{making:?} {ending:?}");
    assert!(ending[held] > 0);
    let seen: HashSet<u64> = state().as_ref().unwrap().pieces.keys().copied().collect();
    assert_eq!(seen.len(), blocks.len() + 1);
}
