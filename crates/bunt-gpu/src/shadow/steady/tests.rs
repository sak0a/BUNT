use super::*;
use std::sync::atomic::Ordering::Relaxed;

const AT: u64 = 0x5_0000_0000;
const LEN: u64 = 0x1_0000;

/// The calling test in a process of its own with the switch on: the table is the process's.
fn switched_on() -> bool {
    crate::host::test_card::apart_with(&[("BUNT_KEPT_ANSWERS", "1")])
}

fn copy(start: u64, len: u64) -> Arc<Shadow> {
    Arc::new(Shadow::new(crate::heaps::stand_in::buffer(), std::ptr::null_mut(), 0, start, len))
}

/// A buffer of the title's with its copy made.
fn put(start: u64, len: u64, copy: Arc<Shadow>, object: Option<Arc<Object>>) {
    let entry = Entry { end: start + len, shadow: Some(copy), taken: false, upload: false, object };
    buffers_mut().insert((start, 0), entry);
}

fn asked(address: u64, len: u64) -> Option<u64> {
    super::super::found(address, len).map(|copy| copy.id)
}

thread_local! {
    /// The thread's asks answered by what it keeps, and by the table.
    pub(super) static ASKED: std::cell::Cell<[u64; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// [`ASKED`] since the last call.
fn asks() -> [u64; 2] {
    ASKED.take()
}

/// Buffers side by side, and what each one's copy is called.
fn row(count: u64) -> Vec<u64> {
    (0..count)
        .map(|n| {
            let copy = copy(AT + n * LEN, LEN);
            let id = copy.id;
            put(AT + n * LEN, LEN, copy, None);
            id
        })
        .collect()
}

#[test]
fn a_thread_that_asks_about_sixteen_buffers_in_turn_goes_to_the_table_once_for_each() {
    if switched_on() {
        return;
    }
    let ids = row(17);
    let round = |count: u64, offset: u64| {
        for n in 0..count {
            assert_eq!(asked(AT + n * LEN + offset, 64), Some(ids[n as usize]));
        }
    };
    round(16, 0);
    assert_eq!(asks(), [0, 16]);
    for offset in [0, 256, LEN - 64] {
        round(16, offset);
    }
    assert_eq!(asks(), [48, 0]);
    // Not past the buffer's end, nor before its start: that is another ask.
    assert_eq!(asked(AT + LEN - 32, 64), None);
    assert_eq!(asked(AT - 32, 64), None);
    assert_eq!(asks(), [0, 0]);
    // Another thread has its own.
    let others = || {
        round(16, 0);
        asks()
    };
    assert_eq!(std::thread::scope(|s| s.spawn(others).join()).unwrap(), [0, 16]);
    // One too many: each is forgotten just before it is asked for.
    round(17, 0);
    asks();
    round(17, 0);
    assert_eq!(asks(), [0, 17]);
}

/// The control: every ask goes to the table, with the same answers.
#[test]
fn without_the_switch_only_the_graphics_heap_is_remembered() {
    if crate::host::test_card::apart() {
        return;
    }
    let ids = row(2);
    let fed = 16 * LEN;
    let mut heap = Arc::into_inner(copy(AT + fed, 16 * LEN)).unwrap();
    heap.fed = true;
    let heap = Arc::new(heap);
    for n in 0..8 {
        put(AT + fed + 2 * n * LEN, LEN, heap.clone(), None);
    }
    for _ in 0..5 {
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(asked(AT + n as u64 * LEN, 64), Some(*id));
        }
    }
    assert_eq!(asks(), [0, 10]);
    for n in 0..8 {
        assert_eq!(asked(AT + fed + 2 * n * LEN, 64), Some(heap.id));
    }
    // (The table's eight and this one are its holders, and the four answers.)
    assert_eq!(Arc::strong_count(&heap), 9 + 4);
}

#[test]
fn sixteen_places_of_the_graphics_heap_are_remembered_too() {
    if switched_on() {
        return;
    }
    let mut heap = Arc::into_inner(copy(AT, 64 * LEN)).unwrap();
    heap.fed = true;
    let heap = Arc::new(heap);
    for n in 0..20 {
        put(AT + 2 * n * LEN, LEN, heap.clone(), None);
    }
    for n in 0..20 {
        assert_eq!(asked(AT + 2 * n * LEN, 64), Some(heap.id));
    }
    assert_eq!(Arc::strong_count(&heap), 21 + 16);
    assert_eq!(asks(), [0, 0], "they are not among the others");
}

#[test]
fn any_change_of_the_table_ends_what_a_thread_remembers() {
    if switched_on() {
        return;
    }
    let ids = row(3);
    let all = || [0, 1, 2].map(|n| asked(AT + n * LEN + 512, 64));
    let before = [Some(ids[0]), Some(ids[1]), Some(ids[2])];
    assert_eq!((all(), all()), (before, before));
    assert_eq!(asks(), [3, 3]);
    // A buffer inside the second one is the innermost there and has no copy yet: not the outer one's.
    insert(7, AT + LEN + 512, 128, Registered::Mirrored);
    assert_eq!(all(), [before[0], None, before[2]]);
    assert_eq!(asks(), [0, 2]);
    unregister(7, AT + LEN + 512);
    assert_eq!(all(), before);
    // The first is released, the third gets another copy.
    unregister(0, AT);
    let other = copy(AT + 2 * LEN, LEN);
    let id = other.id;
    buffers_mut().get_mut(&(AT + 2 * LEN, 0)).unwrap().shadow = Some(other);
    asks();
    assert_eq!(all(), [None, before[1], Some(id)]);
    assert_eq!(asks(), [0, 2]);
    assert_eq!(all(), [None, before[1], Some(id)]);
    assert_eq!(asks(), [2, 0]);
}

/// A released buffer's copy goes at once though a thread remembers it, and one nobody uses is seen to be unused.
#[test]
fn what_a_thread_remembers_keeps_no_copy_alive() {
    if switched_on() {
        return;
    }
    let copy = copy(AT, LEN);
    let (id, weak) = (copy.id, Arc::downgrade(&copy));
    put(AT, LEN, copy, None);
    let (come, wait) = std::sync::mpsc::channel::<()>();
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(move |s| {
        s.spawn(move || {
            assert_eq!([asked(AT, 64), asked(AT, 64)], [Some(id); 2]);
            tell.send(asks()).unwrap();
            let _ = wait.recv();
            assert_eq!(asked(AT, 64), None);
        });
        assert_eq!(told.recv().unwrap(), [1, 1]);
        assert_eq!(weak.strong_count(), 1, "the thread holds the copy");
        unregister(0, AT);
        assert!(weak.upgrade().is_none(), "the released buffer's copy is still there");
        drop(come);
    });
}

/// A buffer object leaves its class with the table untouched: its old copy is no answer from then on.
#[test]
fn a_buffer_object_that_left_its_class_is_looked_up_again() {
    if switched_on() {
        return;
    }
    let object = || Object::new(AT as usize, LEN as usize, 0, 0, crate::bufobj::Heap::Coherent, false, false);
    let ask = || asked(AT, 64);
    let mut uploaded = Arc::into_inner(copy(AT, LEN)).unwrap();
    let of = object();
    uploaded.uploaded = Some(of.clone());
    let _ = uploaded.host_shape.set((LEN, Default::default()));
    let (uploaded, opened) = (Arc::new(uploaded), OPENED.load(Relaxed));
    let id = uploaded.id;
    put(AT, LEN, uploaded, Some(of.clone()));
    assert_eq!([ask(), ask()], [Some(id); 2]);
    assert_eq!(asks(), [1, 1]);
    of.leave(crate::bufobj::Leave::ReadLock);
    // (The mirrored copy it gets instead cannot be made without a device.)
    assert_eq!(ask(), None);
    assert_eq!(OPENED.load(Relaxed), opened + 1, "the table was opened: this shows nothing");
    // Once it has that copy it is remembered as any other.
    let mirrored = copy(AT, LEN);
    let id = mirrored.id;
    put(AT, LEN, mirrored, Some(of));
    asks();
    assert_eq!([ask(), ask()], [Some(id); 2]);
    assert_eq!(asks(), [1, 1]);
}

/// Threads ask while another releases buffers, makes them again and puts smaller ones into them. What a thread
/// gets while the table stood still is what the table holds.
#[test]
fn answers_are_the_table_s_while_it_changes() {
    if switched_on() {
        return;
    }
    const COUNT: u64 = 24;
    row(COUNT);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let [compared, kept, table] = [const { AtomicU64::new(0) }; 3];
    std::thread::scope(|s| {
        for thread in 0..4 {
            let (compared, kept, table) = (&compared, &kept, &table);
            s.spawn(move || {
                let mut n = thread * 7;
                while std::time::Instant::now() < end {
                    for _ in 0..256 {
                        // Twelve of them again and again, then the next twelve.
                        n += 1;
                        let address = AT + (n % 12 + n / 4096 % 2 * 12) * LEN + n % 5 * 0x3000;
                        let opened = OPENED.load(Ordering::Acquire);
                        let got = asked(address, 64);
                        let map = buffers();
                        let holds = holding(&map, address, address + 64)
                            .and_then(|key| map[&key].shadow.as_ref())
                            .map(|copy| copy.id);
                        if OPENED.load(Ordering::Acquire) == opened {
                            assert_eq!(got, holds, "{address:#x}");
                            compared.fetch_add(1, Relaxed);
                        }
                    }
                }
                let asked = asks();
                kept.fetch_add(asked[0], Relaxed);
                table.fetch_add(asked[1], Relaxed);
            });
        }
        s.spawn(|| {
            let mut n = 0;
            while std::time::Instant::now() < end {
                n += 1;
                let start = AT + n * 5 % COUNT * LEN;
                unregister(0, start);
                if n % 3 == 0 {
                    put(start + 0x3000, 0x100, copy(start + 0x3000, 0x100), None);
                } else {
                    unregister(0, start + 0x3000);
                }
                put(start, LEN, copy(start, LEN), None);
                if n % 16 == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        });
    });
    let [compared, kept, table] = [compared, kept, table].map(AtomicU64::into_inner);
    println!("{compared} compared, {kept} from what threads remember, {table} from the table");
    assert!(kept > 1000 && table > 1000, "{kept} {table}");
}
