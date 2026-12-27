// Linux-only harness for isolated recorded-list packet costs. run.py fills the
// two source modules from BUNT's real noted.rs before invoking rustc.
#![allow(dead_code)]
use std::hint::black_box;

type Call = (u32, [u32; 5]);

#[derive(Default)]
struct Sink {
    trace: Option<Vec<Call>>,
    digest: u64,
}

impl Sink {
    // All five draw arguments affect the observable replay result.
    fn consume(&mut self, tag: u32, a: [u32; 5]) {
        if let Some(trace) = &mut self.trace {
            trace.push((tag, a));
        }
        let [i, n, f, b, j] = a.map(u64::from);
        self.digest = self.digest.rotate_left(13).wrapping_add(0xe7037ed1a0b428db)
            ^ (i ^ (n << 32)).wrapping_add(f.rotate_left(11))
            ^ (b << 5).wrapping_add(j.rotate_left(3))
            ^ u64::from(tag);
    }
}

// MODULE START
use super::{Call, Sink, black_box, thread_ns};
use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Condvar};

type This = *const List;

#[derive(Default)]
pub(crate) struct List {
    noted: Arc<Stream>,
    sink: UnsafeCell<Sink>,
}

// Force recorded lists. No host worker, no GPU or title object involved.
fn on() -> bool { true }

fn consume(this: This, tag: u32, a: [u32; 5]) {
    // SAFETY: this points to our live list; the sole thread owns its sink.
    unsafe { &mut *(*this).sink.get() }.consume(tag, a);
}

mod state {
    use super::*;
    pub(super) fn draw_indexed(this: This, i: u32, n: u32, f: u32, b: i32, j: u32) {
        consume(this, 0, [i, n, f, b as u32, j]);
    }
    pub(super) fn dispatch_mesh(this: This, a: u32, b: u32, c: u32) {
        consume(this, 1, [a, b, c, 0, 0]);
    }
    pub(super) fn dispatch(this: This, a: u32, b: u32, c: u32) {
        consume(this, 2, [a, b, c, 0, 0]);
    }
    pub(super) fn graphics_constant(this: This, a: u32, b: u32, c: u32) {
        consume(this, 3, [a, b, c, 0, 0]);
    }
}

// EXTRACTED ITEMS

type Draw = extern "system" fn(This, u32, u32, u32, i32, u32);
type Other = extern "system" fn(This, u32, u32, u32);

#[inline(never)]
fn record(this: This, draw: Draw, input: &[Call]) {
    let other: [Other; 3] = black_box([dispatch_mesh, dispatch, graphics_constant]);
    for &(tag, [i,n,f,b,j]) in input {
        if tag == 0 {
            draw(this, i,n,f,b as i32,j);
        } else {
            other[tag as usize-1](this, i,n,f);
        }
    }
}

fn inspect(list: &List, input: &[Call], compact: bool) {
    // Independently predict every header offset and logical handoff, including
    // the final partial chunk. Never follow pointers before checking offsets.
    let mut physical = 0;
    let mut logical = 0;
    let mut expected = vec![vec![]];
    for &(tag, _) in input {
        let n = if tag == 0 {7} else {5};
        logical += n;
        physical += if tag == 0 && compact {5} else {n};
        expected.last_mut().unwrap().push(physical);
        if logical >= 512 {
            expected.push(vec![]);
            logical = 0;
            physical = 0;
        }
    }
    let stream = &list.noted;
    let line = lock(&stream.line);
    assert_eq!(expected.len(), line.chunks.len()+1);
    // SAFETY: sole recording thread. The borrow ends before drain.
    let open = unsafe { &*stream.open.get() };
    for (words, expected) in line.chunks.iter().chain([open]).zip(expected) {
        assert_eq!(words.len(), expected.last().copied().unwrap_or(0));
        let mut at = 0;
        for end in expected {
            assert_eq!(words[at+1], end as u64);
            at = end;
        }
    }
}

pub(super) fn sample(input: &[Call], compact: bool, iterations: usize, trace: bool) -> (u64, u64, u64, u64) {
    let mut list = List::default();
    let draw: Draw = black_box(if compact { /* PACKED */ } else {draw_indexed});
    if trace {
        list.sink.get_mut().trace = Some(Vec::new());
    }
    let this = &raw const list;
    let (mut rec, mut play, mut wall) = (0,0,0);
    COUNTS[0].store(0,Relaxed);
    for _ in 0..iterations {
        let start = std::time::Instant::now();
        let a = thread_ns();
        record(this, draw, black_box(input));
        if trace {
            inspect(&list, input, compact);
        }
        let b = thread_ns();
        drain(this);
        let c = thread_ns();
        wall += start.elapsed().as_nanos() as u64;
        rec += b-a;
        play += c-b;
        // A real worker would pop pending jobs. We performed the same stream
        // synchronously in drain, so discard those stale jobs outside timing.
        lock(&JOBS).clear();
    }
    assert_eq!(COUNTS[0].load(Relaxed), (input.len()*iterations) as u64);
    assert!(lock(&list.noted.line).chunks.is_empty());
    if trace {
        assert_eq!(list.sink.get_mut().trace.as_deref().unwrap(), input);
        assert_eq!(list.noted.candidate_end.get(), 0);
        // SAVED CHECK
    }
    (rec, play, wall, black_box(list.sink.get_mut().digest))
}
// MODULE END

fn thread_ns() -> u64 {
    #[repr(C)]
    struct Timespec { seconds: i64, nanos: i64 }
    unsafe extern "C" { fn clock_gettime(id:i32, out:*mut Timespec) -> i32; }
    let mut t = Timespec{seconds:0, nanos:0};
    // SAFETY: Linux x86_64 ABI. 3 = CLOCK_THREAD_CPUTIME_ID.
    assert_eq!(unsafe {clock_gettime(3, &mut t)}, 0);
    (t.seconds as u64)*1_000_000_000 + t.nanos as u64
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
    fn shuffle<T>(&mut self, x: &mut [T]) {
        for i in (1..x.len()).rev() {
            x.swap(i,self.next() as usize % (i+1));
        }
    }
}

fn commands(count: usize, indexed: usize, rng: &mut Rng) -> Vec<Call> {
    let mut x = Vec::new();
    for i in 0..count {
        if i < indexed {
            let mut a: [u32;5] = std::array::from_fn(|_| rng.next());
            if i<4 {
                a[3] = [i32::MIN, -9, 0, i32::MAX][i] as u32;
                a[0] = u32::MAX;
                a[4] = u32::MAX;
            }
            x.push((0,a));
        } else {
            x.push((1 + i as u32 % 3, [rng.next(),rng.next(),rng.next(),0,0]));
        }
    }
    rng.shuffle(&mut x);
    x
}

fn run(name: &str, x: &[Call], iterations: usize, verify: bool) -> (u64,u64,u64,u64) {
    match name {
        "stock" => stock::sample(x,false,iterations,verify),
        "off" => port::sample(x,false,iterations,verify),
        "on" => port::sample(x,true,iterations,verify),
        _ => unreachable!(),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let blocks: usize = args[1].parse().unwrap();
    let repeat: usize = args[2].parse().unwrap();
    let mut rng = Rng(args[3].parse().unwrap());
    assert!(rng.0 > 0 && repeat>0);
    let profiles = [0, 80, 1024, 4096];
    for n in [0,1,5,72,73,74,75,102,103,104,512,4096] {
        for k in [0,n/4,n/2,n] {
            let x = commands(n,k,&mut rng);
            for name in ["stock","off","on"] {run(name,&x,1,true);}
        }
    }
    eprintln!("144 exact replay and boundary checks passed");
    if blocks == 0 {return;}
    let comparisons = [("off","on"), ("stock","off"), ("stock","on"), ("off","off")];
    let mut work: Vec<_> = profiles.iter().flat_map(|&k| comparisons.iter().map(move |&pair| (k,pair))).collect();
    println!("block,indexed,a,b,position,arm,calls,repeats,record_ns,replay_ns,wall_ns,digest");
    for block in 0..blocks {
        rng.shuffle(&mut work);
        for &(k,(a,b)) in &work {
            let x = commands(4096,k,&mut rng);
            let mut expected = None;
            let order = if rng.next() & 1 == 0 {[0,1,1,0]} else {[1,0,0,1]};
            for (p,arm) in order.into_iter().enumerate() {
                let name=[a,b][arm];
                run(name,&x,4,false);
                let (rec,play,wall,digest)=run(name,&x,repeat,false);
                assert_eq!(digest,*expected.get_or_insert(digest));
                println!("{block},{k},{a},{b},{p},{arm},{},{repeat},{rec},{play},{wall},{digest}",x.len());
            }
        }
    }
}
