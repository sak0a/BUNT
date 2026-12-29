//! What a list that is recorded and not submitted yet may still read, when
//! the title lets go of it first.
//!
//! A submission counts what is running (`crate::host::retire`); a list that
//! waits to be submitted is in none. So it holds what its commands name
//! itself, until its reset: textures (`HostList::uses`), copies of title
//! memory (`hold_copy`), ray tracing structures with all they lie in
//! (`crate::rt`), pipelines and heaps (`keep`), upscaler contexts (`hold`);
//! what it names through a staged slot stands by the order of lists
//! (`super::stage`). That leaves what no command names: the resources a
//! shader reaches by an index into the view heap, which only the slot holds.
//! These tests are about those, with stand-ins for the device's objects.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{ID3D12DescriptorHeap, ID3D12Resource};
use windows::core::Interface;

use super::host::HostHeap;
use crate::host::{started, test_finished, test_started};

/// An object that counts its references, of `bytes` card memory.
#[repr(C)]
struct Counted {
    methods: *const [usize; 3],
    refs: AtomicU32,
    bytes: u64,
}
// SAFETY: a table that never changes and a count.
unsafe impl Sync for Counted {}

struct Methods([usize; 3]);

fn counted(bytes: u64) -> (ID3D12Resource, &'static Counted) {
    unsafe extern "system" fn query(_: usize, _: usize, _: usize) -> i32 {
        windows::Win32::Foundation::E_NOINTERFACE.0
    }
    unsafe extern "system" fn add(this: *const Counted) -> u32 {
        // SAFETY: a leaked object.
        unsafe { &*this }.refs.fetch_add(1, Relaxed) + 1
    }
    unsafe extern "system" fn release(this: *const Counted) -> u32 {
        // SAFETY: as above.
        let before = unsafe { &*this }.refs.fetch_sub(1, Relaxed);
        assert!(before > 0, "released once too often");
        before - 1
    }
    static METHODS: std::sync::LazyLock<Methods> =
        std::sync::LazyLock::new(|| Methods([query as usize, add as usize, release as usize]));
    let object: &'static Counted = Box::leak(Box::new(Counted {
        methods: &raw const METHODS.0,
        refs: AtomicU32::new(1),
        bytes,
    }));
    // SAFETY: its first word is a table with the three methods of `IUnknown`,
    // the only ones used, and it lives for ever.
    let resource =
        unsafe { crate::host::test_card::stand_in(std::ptr::from_ref(object).cast_mut().cast()) };
    (resource, object)
}

impl Counted {
    fn alive(&self) -> bool {
        self.refs.load(Relaxed) > 0
    }
}

/// `body` in a process of its own: it moves the count of submissions.
fn alone(name: &str, body: impl FnOnce()) {
    const CHILD: &str = "JAXE_TEST_RECORDED_LISTS";
    if std::env::var_os(CHILD).is_some() {
        crate::host::test_card::none();
        return body();
    }
    let name = format!(
        "{}::{name}",
        module_path!()
            .split_once("::")
            .expect("a crate and a module")
            .1
    );
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        // What waited is dropped at the end of a submission, not by a thread
        // told of it then.
        .env("JAXE_FRAME_WORK", "0")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}\n{err}"
    );
    print!("{said}");
}

/// The title's view heap with a host heap of one slot.
fn view_heap() -> Box<super::Heap> {
    // SAFETY: only the references of a stand-in are counted, by the same three
    // methods.
    let none = unsafe { crate::host::test_card::stand_in(counted(0).0.into_raw()) };
    Box::new(super::Heap {
        object: super::Object::new(&super::FUNCTIONS),
        desc: super::HeapDesc {
            kind: super::VIEWS_KIND,
            count: 1,
            flags: super::SHADER_VISIBLE,
            nodes: 0,
        },
        number: super::heap_number(),
        start: 0,
        memory: None,
        host: std::sync::OnceLock::from(Some(HostHeap::slots_alone(none, 1))),
        pending: Default::default(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Event {
    /// The list is recorded: a shader of it picks slot 0 by an index.
    Record,
    /// The title writes another view in the slot; the texture before is only
    /// the slot's.
    Rewrite,
    /// The title releases its view heap.
    Release,
    /// The list's submission starts, and ends; the list is reset then.
    Run,
    Ran,
    /// The list is reset without having been submitted.
    Reset,
    /// Another submission.
    Other,
    OtherRan,
}
use Event::*;

/// Every order of `events` that keeps each of `before`'s pairs.
fn orders(events: &[Event], before: &[(Event, Event)]) -> Vec<Vec<Event>> {
    fn more(
        left: &mut Vec<Event>,
        done: &mut Vec<Event>,
        before: &[(Event, Event)],
        out: &mut Vec<Vec<Event>>,
    ) {
        if left.is_empty() {
            out.push(done.clone());
        }
        for i in 0..left.len() {
            let e = left[i];
            if before.iter().any(|&(a, b)| b == e && left.contains(&a)) {
                continue;
            }
            left.remove(i);
            done.push(e);
            more(left, done, before, out);
            done.pop();
            left.insert(i, e);
        }
    }
    let mut out = Vec::new();
    more(&mut events.to_vec(), &mut Vec::new(), before, &mut out);
    out
}

/// One order of events. Whatever the slot shows while the list runs is alive
/// until the list has run, and nothing is left once the list is reset and no
/// submission runs.
fn play(order: &[Event]) {
    let show = |heap: &super::Heap| {
        let (texture, object) = counted(1);
        heap.host().unwrap().slot_shows(0, texture);
        object
    };
    let heap = view_heap();
    let mut shown = show(&heap);
    let mut heap = Some(heap);
    let mut all = vec![shown];
    let mut held = Vec::new();
    // What the running list may have read.
    let mut read: Vec<&'static Counted> = Vec::new();
    let mut flights: Vec<(Event, u64, bool)> = Vec::new();
    let end = |flights: &mut Vec<(Event, u64, bool)>, which| {
        flights.iter_mut().find(|f| f.0 == which).unwrap().2 = true;
        // They end in their order (`crate::host`'s `FINISHED`).
        while flights.first().is_some_and(|f| f.2) {
            test_finished(flights.remove(0).1);
        }
    };
    for &event in order {
        match event {
            Record => held.push(heap.as_ref().unwrap().host().unwrap().for_list()),
            Rewrite => {
                shown = show(heap.as_ref().unwrap());
                all.push(shown);
                if !read.is_empty() {
                    read.push(shown);
                }
            }
            Release => drop(heap.take()),
            Run => {
                flights.push((Run, test_started(), false));
                read.push(shown);
            }
            Ran => {
                read.clear();
                end(&mut flights, Run);
                held.clear();
            }
            Reset => held.clear(),
            Other => flights.push((Other, test_started(), false)),
            OtherRan => end(&mut flights, Other),
        }
        assert!(
            read.iter().all(|o| o.alive()),
            "{order:?}: the running list reads freed memory after {event:?}"
        );
    }
    drop(heap);
    assert!(flights.is_empty());
    assert!(
        all.iter().all(|o| !o.alive()),
        "{order:?}: something is kept for good"
    );
}

/// Whatever the order of the title's calls and the submissions.
#[test]
fn a_recorded_list_never_reads_a_freed_resource_through_the_view_heap() {
    alone(
        "a_recorded_list_never_reads_a_freed_resource_through_the_view_heap",
        || {
            let always = [
                (Record, Run),
                (Run, Ran),
                (Rewrite, Release),
                (Record, Release),
                (Other, OtherRan),
            ];
            let run = orders(
                &[Record, Rewrite, Release, Run, Ran, Other, OtherRan],
                &always,
            );
            let reset = orders(
                &[Record, Rewrite, Release, Reset, Other, OtherRan],
                &[
                    (Record, Reset),
                    (Rewrite, Release),
                    (Record, Release),
                    (Other, OtherRan),
                ],
            );
            for order in run.iter().chain(&reset) {
                play(order);
            }
            println!(
                "{} orders with the list run, {} with it reset unsubmitted",
                run.len(),
                reset.len()
            );
        },
    );
}

/// A list the title records and neither submits nor resets. Textures come and
/// go at the rate that filled 20 GB of card memory in a minute where all
/// freed memory waited for the lists recorded before (vodka-continued
/// 5a12b2f). Here such a list keeps what the slots of its own heap show, and
/// not what they showed.
#[test]
fn a_list_never_submitted_keeps_no_more_than_its_heap_shows() {
    alone(
        "a_list_never_submitted_keeps_no_more_than_its_heap_shows",
        || {
            const FRAMES: u64 = 60 * 60;
            const EACH: u64 = 5_700_000;
            let heap = view_heap();
            let host = heap.host().unwrap();
            let _never = host.for_list();
            let mut all: Vec<&'static Counted> = Vec::new();
            let mut most = 0;
            for _ in 0..FRAMES {
                let running = test_started();
                let (texture, object) = counted(EACH);
                all.push(object);
                host.slot_shows(0, texture);
                most = most.max(
                    all.iter()
                        .rev()
                        .take(64)
                        .filter(|o| o.alive())
                        .map(|o| o.bytes)
                        .sum(),
                );
                test_finished(running);
            }
            let left: u64 = all.iter().filter(|o| o.alive()).map(|o| o.bytes).sum();
            println!(
                "a list never submitted, {FRAMES} frames: at most {} MB alive, {} MB at the end; {} MB if all freed \
             memory waited for it",
                most >> 20,
                left >> 20,
                (FRAMES * EACH) >> 20
            );
            assert_eq!(left, EACH);
            assert!(most <= 2 * EACH);
            assert!(started() >= FRAMES);
        },
    );
}
