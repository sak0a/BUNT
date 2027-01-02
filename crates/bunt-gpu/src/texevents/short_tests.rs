//! A placed texture's upload that a drain has no upload memory for: what the
//! texture shows meanwhile, and that its bytes come once there is some.

use super::*;
use std::sync::atomic::AtomicBool;

/// The host gives no upload memory, and how often it was asked.
static REFUSE: AtomicBool = AtomicBool::new(false);
static ASKED: AtomicU64 = AtomicU64::new(0);

pub(super) fn refused() -> bool {
    REFUSE.load(Relaxed) && {
        ASKED.fetch_add(1, Relaxed);
        true
    }
}

fn asked() -> u64 {
    ASKED.swap(0, Relaxed)
}

/// Runs `test` of this file in a process of its own: the queue and the
/// registry are the process's.
fn alone(name: &str, test: impl FnOnce()) {
    const CHILD: &str = "BUNT_TEST_SHORT_UPLOAD";
    if std::env::var_os(CHILD).is_some() {
        crate::host::test_card::none();
        return test();
    }
    let name = format!("texevents::short_tests::{name}");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && log.contains("test result: ok. 1 passed"),
        "{log}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// 64 x 64 texels of four bytes, one level, in rows: the title's bytes are the
/// upload's.
const KEY: [u32; 14] = [3, 0, 0, 0, 64, 0, 64, 1 | (1 << 16), 28, 1, 0, 1, 0, 0];
const BYTES: usize = 64 * 64 * 4;

/// A resource whose methods are never called but to count its references.
fn stand_in() -> ID3D12Resource {
    unsafe extern "system" fn counted(_: *mut std::ffi::c_void) -> u32 {
        1
    }
    type Methods = [unsafe extern "system" fn(*mut std::ffi::c_void) -> u32; 16];
    static TABLE: Methods = [counted; 16];
    struct Object(#[allow(dead_code)] *const Methods);
    // SAFETY: only read, by any thread.
    unsafe impl Sync for Object {}
    static OBJECT: Object = Object(&raw const TABLE);
    // SAFETY: an object that lives for ever, whose table answers AddRef and
    // Release (entries 1 and 2), the only calls the tests make.
    unsafe { crate::host::test_card::stand_in((&raw const OBJECT).cast_mut().cast()) }
}

fn footprint(
    width: u32,
    height: u32,
    depth: u32,
    pitch: u32,
) -> D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
    let mut f = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
    f.Footprint.Width = width;
    f.Footprint.Height = height;
    f.Footprint.Depth = depth;
    f.Footprint.RowPitch = pitch;
    f
}

fn part(footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT, rows: u32) -> crate::texture::Part {
    crate::texture::Part {
        mip: 0,
        slice: 0,
        footprint,
        rows,
    }
}

/// A texture placed at the title's `bytes`, made on a card that is not there,
/// its event's upload queued.
fn placed(bytes: &[u8]) -> (u64, Arc<Hosted>) {
    assert_eq!(bytes.len(), BYTES);
    let shape = make_shape(&KEY, 0, false).unwrap();
    let _ = shape.footprints.set(Some(Footprints {
        parts: vec![part(footprint(64, 64, 1, 256), 64)],
        subresources: vec![0],
        total: BYTES as u64,
    }));
    let mut hosted = Arc::into_inner(lookup_tests::loaded(&shape, Some(stand_in()))).unwrap();
    hosted.kind = NEW;
    let (address, shape, hosted) = (bytes.as_ptr() as u64, Arc::new(shape), Arc::new(hosted));
    with_registry(|r| {
        hosted.enter();
        r.entries.insert(
            address,
            Entry {
                key: crate::resource::placed_desc_key(&KEY),
                first: 0,
                serial: SERIAL.fetch_add(1, Relaxed),
                kind: NEW,
                shape: shape.clone(),
                hosted: hosted.clone(),
                hash: None,
                frame: 0,
                #[cfg(feature = "diagnostics")]
                chain: Default::default(),
            },
        );
    });
    queue(address, &shape, &hosted);
    (address, hosted)
}

fn queue(address: u64, shape: &Arc<Shape>, hosted: &Arc<Hosted>) {
    hosted.queued.fetch_add(1, Relaxed);
    with_queue(|q| {
        q.uploads.push(Pending {
            late: Late::new(hosted.clone(), shape.clone(), address),
            frame: 0,
        })
    });
}

/// The host has upload memory again: an arena, whose bytes these are.
fn memory_is_back() -> &'static [u8] {
    REFUSE.store(false, Relaxed);
    let arena = Box::leak(vec![0xEEu8; ARENA as usize].into_boxed_slice());
    let data = arena.as_mut_ptr();
    with_queue(|q| {
        q.arena = Some(Arena {
            buffer: stand_in(),
            data,
            used: 0,
        })
    });
    // SAFETY: leaked, and read only once a drain has written it.
    unsafe { std::slice::from_raw_parts(data, ARENA as usize) }
}

fn left() -> usize {
    with_queue(|q| q.uploads.len())
}

/// A drain, and what `texture_send` does with it for submission `number`:
/// for each texture, whether it is given a copy, and whether zeros.
fn drain(number: u64) -> Vec<(bool, bool)> {
    let Some(drained) = take() else {
        return Vec::new();
    };
    drained
        .uploads
        .iter()
        .map(|u| {
            let given = (u.from.is_some(), u.zeros);
            u.sent(number);
            given
        })
        .collect()
}

const COPY: (bool, bool) = (true, false);
const ZERO: (bool, bool) = (false, true);

#[test]
fn an_upload_with_no_memory_is_copied_by_a_later_drain() {
    alone(
        "an_upload_with_no_memory_is_copied_by_a_later_drain",
        || {
            let mut title: Vec<u8> = (0..BYTES).map(|i| (i % 251) as u8).collect();
            REFUSE.store(true, Relaxed);
            let (_, hosted) = placed(&title);
            drain(1);
            assert!(asked() > 0, "the drain asked for memory");
            let arena = memory_is_back();
            // The title's bytes as they are when they are read.
            title[..4].fill(0xAB);
            assert_eq!(drain(2), [COPY], "the upload is lost");
            assert_eq!(arena[..BYTES], title[..]);
            assert_eq!(hosted.sent.load(Relaxed), 2);
            assert_eq!((left(), pending_bytes()), (0, Some(0)));
            assert_eq!(hosted.queued.load(Relaxed), 0);
            assert!(drain(3).is_empty());
        },
    );
}

#[test]
fn a_texture_without_its_first_copy_holds_zeros_and_no_slot_waits_less() {
    alone(
        "a_texture_without_its_first_copy_holds_zeros_and_no_slot_waits_less",
        || {
            let title = vec![7u8; BYTES];
            REFUSE.store(true, Relaxed);
            let (address, hosted) = placed(&title);
            let mut desc = [0; 16];
            desc[0] = 28;
            desc[1] = 4;
            desc[5] = 1;
            desc[10] = address as u32;
            desc[11] = (address >> 32) as u32;
            let view = View::Placed(false, KEY, desc);
            assert!(
                matches!(hold(9, 11, &view, false), Hold::Keep),
                "held on nothing"
            );
            assert_eq!(drain(1), [ZERO], "lists may read it from here on");
            assert!(hosted.ready() && hosted.unfilled());
            // The slot goes on showing what it shows, and nothing is sent again.
            assert!(due().is_empty());
            assert!(drain(2).is_empty());
            assert_eq!(left(), 1);
            memory_is_back();
            // (The first submission: no list may run before the copy.)
            assert_eq!(drain(1), [COPY]);
            assert!(!hosted.unfilled());
            assert_eq!(due(), [9]);
            assert!(matches!(hold(9, 11, &view, false), Hold::Make(Some(_), _)));

            // An update with no memory leaves what the texture holds, and comes.
            REFUSE.store(true, Relaxed);
            with_queue(|q| q.arena = None);
            ours(address as usize, 4);
            assert!(drain(4).is_empty());
            assert_eq!(left(), 1);
            memory_is_back();
            assert_eq!(drain(5), [COPY]);
        },
    );
}

#[test]
fn what_is_released_or_replaced_meanwhile_is_given_up() {
    alone("what_is_released_or_replaced_meanwhile_is_given_up", || {
        let title = [vec![1u8; BYTES], vec![2u8; BYTES]];
        REFUSE.store(true, Relaxed);
        let (address, released) = placed(&title[0]);
        let (_, replaced) = placed(&title[1]);
        assert_eq!(drain(1), [ZERO, ZERO]);
        release(address, 1, RELEASES);
        replaced.leave();
        memory_is_back();
        assert_eq!(drain(2), [(false, false); 2], "neither is copied");
        assert_eq!(left(), 0);
        for hosted in [&released, &replaced] {
            assert!(hosted.unfilled(), "it was never sent its bytes");
        }
        // Released before any drain: moved only, as ever.
        let (address, hosted) = placed(&title[0]);
        release(address, 1, RELEASES);
        assert_eq!(drain(3), [(false, false)]);
        assert_eq!(hosted.sent.load(Relaxed), 3);
    });
}

#[test]
fn a_refusal_stops_the_asking_for_a_while_but_not_what_fits() {
    alone(
        "a_refusal_stops_the_asking_for_a_while_but_not_what_fits",
        || {
            let title = [vec![1u8; BYTES], vec![2u8; BYTES]];
            REFUSE.store(true, Relaxed);
            let (_, first) = placed(&title[0]);
            let start = crate::host::now_ms();
            drain(1);
            assert_eq!(first.sent.load(Relaxed), 0);
            assert!(asked() > 0);
            // Check the real refusal first. Keep a finite future deadline
            // for the early drains even when this process is descheduled.
            let future = start + 86_400_000;
            let until = SHORT_UNTIL.swap(future, Relaxed);
            assert_ne!(SHORT_MS, 0);
            assert!((start + SHORT_MS..=crate::host::now_ms() + SHORT_MS).contains(&until));
            drain(2);
            drain(3);
            assert_eq!(asked(), 0, "not at each submission");
            assert_eq!(SHORT_UNTIL.load(Relaxed), future);
            // Room there is needs no asking: an arena another upload brought.
            memory_is_back();
            REFUSE.store(true, Relaxed);
            assert_eq!(drain(4), [COPY]);
            // The first real copy can also ask for the buffer of zeros.
            // Only count requests from the next drain.
            let _ = asked();
            with_queue(|q| q.arena = None);
            SHORT_UNTIL.store(0, Relaxed);
            placed(&title[1]);
            drain(5);
            assert!(asked() > 0, "and later the host is asked again");
        },
    );
}

#[test]
fn another_upload_of_the_same_drain_fills_the_texture_instead_of_zeros() {
    alone(
        "another_upload_of_the_same_drain_fills_the_texture_instead_of_zeros",
        || {
            let title = vec![3u8; BYTES];
            REFUSE.store(true, Relaxed);
            let (address, hosted) = placed(&title);
            let shape = with_queue(|q| q.uploads[0].late.shape.clone());
            queue(address, &shape, &hosted);
            // A texture worker had memory for the second.
            with_queue(|q| {
                *q.uploads[1].late.state() = Bytes::Read(Some((stand_in(), 0)), BYTES as u64);
                q.bytes = BYTES as u64;
            });
            assert_eq!(drain(1), [COPY]);
            assert_eq!(hosted.sent.load(Relaxed), 1);
            assert_eq!((left(), pending_bytes()), (1, Some(0)));
        },
    );
}

/// The first copy is on the copy queue, not taken over by the graphics queue
/// yet (`host/stream_copy.rs` parks it), when an update finds no memory.
#[test]
fn a_copy_on_its_way_is_not_covered_with_zeros() {
    alone("a_copy_on_its_way_is_not_covered_with_zeros", || {
        let title = [vec![9u8; BYTES], vec![8u8; BYTES]];
        let (address, parked) = placed(&title[0]);
        memory_is_back();
        let first = take().expect("the first copy");
        assert!(first.uploads[0].from.is_some() && !parked.ready());
        REFUSE.store(true, Relaxed);
        with_queue(|q| q.arena = None);
        ours(address as usize, 4);
        // Beside it one that never had a copy.
        let (_, never) = placed(&title[1]);
        let drained = take().expect("the zeros of the second");
        let zeros: Vec<_> = drained.uploads.iter().filter(|u| u.zeros).collect();
        assert!(
            !zeros.iter().any(|u| Arc::ptr_eq(&u.hosted, &parked)),
            "zeros over the copy that was sent"
        );
        assert!(zeros.iter().any(|u| Arc::ptr_eq(&u.hosted, &never)));
        drained.uploads.iter().for_each(|u| u.sent(2));
        // Nor where the update's bytes cannot be detiled.
        with_queue(|q| *q.uploads[0].late.state() = Bytes::Read(None, 0));
        let drained = take().expect("the upload without a copy");
        assert!(drained.uploads.iter().all(|u| !u.zeros));
    });
}

#[test]
fn one_upload_waits_for_each_texture_however_often_it_is_written() {
    alone(
        "one_upload_waits_for_each_texture_however_often_it_is_written",
        || {
            let mut title = [vec![9u8; BYTES], vec![8u8; BYTES]];
            REFUSE.store(true, Relaxed);
            let (address, hosted) = placed(&title[0]);
            let (_, other) = placed(&title[1]);
            for n in 1..200 {
                ours(address as usize, 4);
                drain(n);
                assert!(
                    left() <= 2,
                    "{} wait after {n} updates of one texture",
                    left()
                );
            }
            assert_eq!(hosted.queued.load(Relaxed), 1);
            title[0].fill(0xAB);
            let arena = memory_is_back();
            assert_eq!(drain(200), [COPY, COPY]);
            let bytes: std::collections::BTreeSet<_> =
                [&arena[..BYTES], &arena[BYTES..2 * BYTES]].into();
            assert_eq!(
                bytes,
                [&title[0][..], &title[1][..]].into(),
                "the last bytes"
            );
            for h in [&hosted, &other] {
                assert_eq!((h.sent.load(Relaxed), h.queued.load(Relaxed)), (200, 0));
            }
            assert_eq!((left(), pending_bytes()), (0, Some(0)));
        },
    );
}

/// Which of the uploads that wait are kept: the last of each texture, place and
/// range. Fewer levels do not stand in for more, and nothing changes places.
#[test]
fn of_the_uploads_that_wait_the_last_of_each_range_is_kept_in_its_place() {
    let shape = |held| {
        let mut shape = make_shape(&KEY, 0, false).unwrap();
        shape.held = held;
        Arc::new(shape)
    };
    let (all, small) = (shape(0), shape(2));
    let hosted = || lookup_tests::loaded(&all, Some(stand_in()));
    let (a, b) = (hosted(), hosted());
    let mut left: Vec<Pending> = [
        (&a, &all, 64),
        (&a, &small, 64),
        (&b, &all, 64),
        // Read by a texture worker just now.
        (&a, &all, 64),
        (&a, &small, 64),
        (&a, &all, 128),
        (&a, &all, 64),
        (&a, &small, 64),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (hosted, shape, address))| {
        hosted.queued.fetch_add(1, Relaxed);
        Pending {
            late: Late::new(hosted.clone(), shape.clone(), address),
            frame: n as u64,
        }
    })
    .collect();
    *left[3].late.state() = Bytes::Reading(16);
    let gone = left[0].late.clone();
    one_of_each(&mut left);
    let kept: Vec<_> = left.iter().map(|p| p.frame).collect();
    assert_eq!(kept, [2, 3, 5, 6, 7]);
    assert!(
        matches!(*gone.state(), Bytes::Dropped),
        "a worker would read it"
    );
    assert_eq!([&a, &b].map(|h| h.queued.load(Relaxed)), [4, 1]);
    one_of_each(&mut left);
    assert_eq!(left.len(), 5);
}

/// More than a frame should take waits when memory comes back: it goes over
/// several frames, and what is new goes at once.
#[test]
fn what_waited_for_memory_comes_a_part_at_a_time() {
    alone("what_waited_for_memory_comes_a_part_at_a_time", || {
        const MANY: usize = 700;
        let title = vec![5u8; BYTES * (MANY + 1)];
        let at = |n: usize| &title[n * BYTES..][..BYTES];
        REFUSE.store(true, Relaxed);
        let waiting: Vec<_> = (0..MANY).map(|n| placed(at(n)).1).collect();
        drain(1);
        assert_eq!(left(), MANY);
        memory_is_back();
        SHORT_UNTIL.store(0, Relaxed);
        let (_, new) = placed(at(MANY));
        let (mut frames, mut sent) = (0, 0);
        while left() > 0 {
            frames += 1;
            assert!(frames < 20, "{} never come", left());
            let copies = drain(2).iter().filter(|&&c| c == COPY).count();
            assert!(new.sent.load(Relaxed) != 0, "the new one waited too");
            assert!(copies > 0, "nothing comes");
            assert_eq!(
                SHORT_UNTIL.load(Relaxed),
                0,
                "what waits its turn is no refusal"
            );
            let bytes = copies * BYTES;
            assert!(bytes <= (8 << 20) + BYTES, "{bytes} bytes in one drain");
            sent += copies;
            // (Another frame, or as long as one.)
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        assert_eq!((sent, frames), (MANY + 1, 2));
        assert!(waiting.iter().all(|h| h.sent.load(Relaxed) != 0));
        assert_eq!(pending_bytes(), Some(0));
    });
}

#[test]
fn a_frame_takes_so_much_of_what_waited_and_one_upload_at_least() {
    const MIB: u64 = 1 << 20;
    let mut again = Again::default();
    again.begin(1, 1_000);
    for _ in 0..4 {
        assert!(again.admits(2 * MIB));
        again.bytes += 2 * MIB;
    }
    assert!(!again.admits(1));
    // Another drain of the frame, then the next frame.
    again.begin(1, 1_000 + AGAIN_MS - 1);
    assert!(!again.admits(1));
    again.begin(2, 1_001);
    assert!(
        again.admits(40 * MIB),
        "one larger than all of it comes too"
    );
    again.bytes += 40 * MIB;
    assert!(!again.admits(1));
    // No frame ends while the title loads.
    again.begin(2, 1_001 + AGAIN_MS);
    assert!(again.admits(1));
}

/// Every row of every slice of each level is written once, from inside the
/// buffer.
#[test]
fn zeros_reach_every_row() {
    for (footprint, rows, texels) in [
        (footprint(64, 64, 1, 256), 64, 1),
        // BC7, 2048 x 2048: 512 rows of blocks.
        (footprint(2048, 2048, 1, 8192), 512, 4),
        (footprint(4, 4, 1, 256), 1, 4),
        // The widest row, and a volume.
        (footprint(16384, 9, 1, 16384 * 16), 9, 1),
        (footprint(128, 100, 33, 512), 100, 1),
        (footprint(8192, 100, 3, 65536), 100, 1),
    ] {
        let f = Footprints {
            parts: vec![part(footprint, rows)],
            subresources: vec![5],
            total: 0,
        };
        let mut seen = std::collections::BTreeMap::new();
        for (sub, [y, z], f) in zero_parts(&f) {
            let f = f.Footprint;
            assert_eq!((sub, f.Width, f.Depth), (5, footprint.Footprint.Width, 1));
            assert_eq!((y % texels, f.Height % texels), (0, 0));
            assert!(u64::from(f.RowPitch) * u64::from(f.Height / texels) <= ZEROS);
            for row in y / texels..(y + f.Height) / texels {
                *seen.entry((z, row)).or_insert(0) += 1;
            }
        }
        assert_eq!(seen.len() as u32, rows * footprint.Footprint.Depth);
        assert!(seen.values().all(|&n| n == 1));
    }
}

fn submitted(h: &crate::host::Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
    let list = h.new_list().expect("a list");
    record(&list.list);
    list.close();
    h.execute(&[&list]);
    let since = std::time::Instant::now();
    while crate::host::finished() < crate::host::started() {
        assert!(since.elapsed().as_secs() < 30, "the submission never ends");
        std::thread::yield_now();
    }
}

/// The bytes of `texture`, of [`KEY`], which is in `state` and stays so.
fn texels(
    h: &crate::host::Host,
    texture: &ID3D12Resource,
    state: D3D12_RESOURCE_STATES,
) -> Vec<u8> {
    let buffer = h
        .read_back_buffer(crate::hostmem::Pool::ReadBack, BYTES as u64)
        .expect("a read-back buffer");
    // SAFETY: a live texture in `from`, in a list that runs before this ends.
    let moved = |list: &ID3D12GraphicsCommandList, from, to| unsafe {
        list.ResourceBarrier(&[crate::host::transition(texture, from, to)]);
    };
    submitted(h, |list| {
        moved(list, state, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let mut whole = footprint(64, 64, 1, 256);
        whole.Footprint.Format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(28);
        // SAFETY: the texture's one level, inside the buffer.
        unsafe {
            list.CopyTextureRegion(
                &D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&buffer),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: whole,
                    },
                },
                0,
                0,
                0,
                &D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(texture),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: 0,
                    },
                },
                None,
            );
        }
        moved(list, D3D12_RESOURCE_STATE_COPY_SOURCE, state);
    });
    let mut data = std::ptr::null_mut();
    // SAFETY: a read-back buffer of that size which the card has written.
    unsafe {
        buffer.Map(0, None, Some(&mut data)).expect("mapped");
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), BYTES).to_vec();
        buffer.Unmap(0, None);
        bytes
    }
}

/// The same with a card: zeros after the drain without memory, the title's
/// bytes after the next, and nothing for the debug layer to say.
#[test]
#[ignore = "isolated D3D12 host, best with BUNT_D3D12_DEBUG=1"]
fn a_texture_on_the_card_holds_zeros_then_its_bytes() {
    let h = crate::host::host().expect("D3D12");
    let submit = || submitted(h, |_| ());
    let show = |title: &[u8]| {
        let address = title.as_ptr() as u64;
        let mut desc = [0; 16];
        desc[0] = 28;
        desc[1] = 4;
        desc[5] = 1;
        desc[10] = address as u32;
        desc[11] = (address >> 32) as u32;
        super::placed(&View::Placed(false, KEY, desc));
        with_registry(|r| r.entries.get(&address).map(|e| e.hosted.clone())).expect("an entry")
    };
    // Fill what the next texture's memory is likely to be with other texels,
    // and have the zeros made while there is memory.
    let others: Vec<_> = (0..8).map(|_| vec![0x5Au8; BYTES]).collect();
    let kept: Vec<_> = others.iter().map(|t| show(t)).collect();
    submit();
    for (title, hosted) in others.iter().zip(kept) {
        release(title.as_ptr() as u64, 1, RELEASES);
        drop(hosted);
    }
    for _ in 0..4 {
        submit();
    }
    // No arena, and none to be had.
    REFUSE.store(true, Relaxed);
    with_queue(|q| {
        q.arena = None;
        q.spares.clear();
    });
    let title: Vec<u8> = (0..BYTES).map(|i| (i % 251) as u8).collect();
    let hosted = show(&title);
    submit();
    assert!(hosted.unfilled(), "it had no copy");
    let shown = || texels(h, hosted.made().expect("made"), hosted.rest());
    assert!(shown().iter().all(|&b| b == 0), "it shows other texels");
    REFUSE.store(false, Relaxed);
    SHORT_UNTIL.store(0, Relaxed);
    submit();
    assert!(!hosted.unfilled() && shown() == title);
    assert_eq!(h.log_messages(), None);
}
