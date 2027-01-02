use super::*;
use crate::allocators::{COMPUTE, DIRECT};
use crate::host::stand_in::{self, Command};
use crate::host::{Host, test_card};
use crate::queues;

/// Work by its groups in x, which a stand-in's card knows it by.
fn sends(list: &HostList, name: &'static str, x: u32) {
    if on() {
        begin(list, "dispatch", name, Open::Pass);
    }
    list.note_gpu_work();
    // SAFETY: a stand-in.
    unsafe { list.list.Dispatch(x, 1, 1) };
    dispatched(list);
}

/// The card runs `list` up to the dispatch of `hangs` groups, which never ends. Of what is behind that, `more` begins
/// are still seen, as of work that no barrier holds back.
fn runs(list: &HostList, hangs: Option<u32>, mut more: usize) {
    let mut stuck = false;
    for command in stand_in::commands(&list.list) {
        match command {
            Command::Dispatch(x) => stuck |= Some(x) == hangs,
            Command::Write(at, value, mode) => {
                if stuck && (mode != IN.0 || more == 0) {
                    continue;
                }
                more -= usize::from(stuck);
                // SAFETY: the stand-in's card address is the processor's.
                unsafe { &*(at as *const AtomicU32) }.store(value, Relaxed);
            }
        }
    }
}

fn open(host: &Host, kind: usize) -> HostList {
    host.new_list_for(kind).unwrap()
}

/// Two queues, each with a list that is through and one in which a program never ends. What the log says at the removal
/// names both, and what ran ahead of them. The numbers are those of the submissions.
#[test]
fn a_removal_names_the_program_that_has_not_ended() {
    let run = |marks: &str| test_card::apart_log(&[("JAXE_CARD_MARKS", marks), ("JAXE_LOG", "info"), ("NO_COLOR", "1")]);
    if let Some(log) = run("0") {
        assert!(!log.contains("card marks"), "{log}");
        let log = run("1").unwrap();
        let told: Vec<&str> = log.lines().filter_map(|l| l.split_once("cardmarks: ").map(|l| l.1)).collect();
        let at = |what: &str| told.iter().position(|l| l.contains(what)).unwrap_or_else(|| panic!("{what}: {log}"));
        // The last ten of fourteen, and the one that hangs.
        let graphics = at("card marks, graphics queue: submission 1, list 1 (2 of 2), 14 pieces of work: 12 begun, 11 ended; one has begun and not ended");
        let names: Vec<_> = (3..=12).map(|n| {
            let state = if n == 12 { "begun, not ended" } else { "ended" };
            format!("  number {n}, dispatch: {}: {state}", if n == 12 { "the lamps" } else { "before" })
        }).collect();
        assert_eq!(told[graphics + 1..graphics + 11], names, "{log}");
        assert_eq!(told[graphics + 11], "card marks, graphics queue: 1 lists begun and not through, 0 not begun");
        // Nothing kept the next one back, and a third list waits behind.
        let compute = at("card marks, compute queue: submission 2, list 0 (1 of 2), 3 pieces of work: 3 begun, 1 ended; 2 have begun and not ended");
        assert_eq!(
            told[compute + 1..compute + 5],
            [
                "  number 1, dispatch: first: ended",
                "  number 2, dispatch: the sprites: begun, not ended",
                "  number 3, dispatch: beside it: begun, not ended",
                "card marks, compute queue: 1 lists begun and not through, 1 not begun",
            ]
        );
        assert!(at("card marks: 0 lists had come back whole before") > compute);
        return;
    }
    jaxe_core::logging::init();
    let host = stand_in::install();
    let (through, lamps) = (open(host, DIRECT), open(host, DIRECT));
    let (sprites, behind) = (open(host, COMPUTE), open(host, COMPUTE));
    sends(&through, "before", 1);
    (1..=11).for_each(|x| sends(&lamps, "before", x));
    sends(&lamps, "the lamps", 99);
    (12..=13).for_each(|x| sends(&lamps, "behind", x));
    sends(&sprites, "first", 1);
    sends(&sprites, "the sprites", 99);
    sends(&sprites, "beside it", 3);
    sends(&behind, "behind", 1);
    if !on() {
        pass(&through, "layer: FSR");
        draw(&through, || None, false);
        no_draw(&through);
        barrier(&through);
    }
    for list in [&through, &lamps, &sprites, &behind] {
        list.close();
    }
    host.execute(&[&through, &lamps]);
    submitted(&[&sprites, &behind], 2, queues::COMPUTE);
    if !on() {
        let dispatches = |l: &HostList| stand_in::commands(&l.list).iter().all(|c| matches!(c, Command::Dispatch(_)));
        assert!([&through, &lamps, &sprites, &behind].into_iter().all(dispatches), "off, nothing is written");
    }
    runs(&through, None, 0);
    runs(&lamps, Some(99), 0);
    runs(&sprites, Some(99), 1);
    crate::host::log_removal_context();
}

fn written(list: &HostList) -> Vec<(u64, u32, i32)> {
    let at = lock(&list.marks.now).as_ref().map_or(0, |r| r.kept.cell.gpu());
    stand_in::commands(&list.list)
        .into_iter()
        .filter_map(|c| match c {
            Command::Write(to, value, mode) => Some((to - at, value, mode)),
            Command::Dispatch(_) => None,
        })
        .collect()
}

/// Draws in a row with one pipeline are one piece of work, up to another pipeline, to something that is no draw or to
/// the list's end. A pass of the layer's goes up to the next piece. Each begin is written as the work ahead has begun,
/// each end as it has ended.
#[test]
fn a_run_of_draws_is_one_piece_of_work() {
    if test_card::apart_with(&[("JAXE_CARD_MARKS", "1")]) {
        return;
    }
    let host = stand_in::install();
    let list = open(host, DIRECT);
    let draws = |pipeline: usize| begin(&list, "draws", "a mesh", Open::Draws(pipeline));
    (0..3).for_each(|_| draws(0x10));
    (0..2).for_each(|_| draws(0x20));
    list.note_gpu_work();
    list.note_gpu_work();
    draws(0x20);
    pass(&list, "layer: FSR");
    pass(&list, "title: copies");
    pass(&list, crate::cardzones::START);
    list.note_gpu_work();
    sends(&list, "a program", 1);
    draws(0x20);
    list.note_barriers(&[], &[]);
    list.close();
    let (i, o) = (IN.0, OUT.0);
    assert_eq!(
        written(&list),
        [
            (BEGUN, 1, i),
            (ENDED, 1, o), (BEGUN, 2, i),
            (ENDED, 2, o),
            (BEGUN, 3, i),
            (ENDED, 3, o), (BEGUN, 4, i),
            (ENDED, 4, o), (BEGUN, 5, i),
            (ENDED, 5, o),
            (BEGUN, 6, i),
            (ENDED, 6, o),
            (THROUGH, 1, o),
        ]
    );
    assert_eq!(list.marks.now.lock().unwrap().as_ref().unwrap().kept.marks.lock().unwrap().len(), 6);
    // A list with no such work has the card write nothing.
    let copies = open(host, DIRECT);
    copies.note_gpu_work();
    copies.close();
    assert!(written(&copies).is_empty() && copies.marks.cell.get().is_none());
}

/// What a list came to stays known once it is taken into use again, in the same place.
#[test]
fn a_list_used_again_does_not_change_what_was_told_of_it() {
    if test_card::apart_with(&[("JAXE_CARD_MARKS", "1")]) {
        return;
    }
    let host = stand_in::install();
    let list = open(host, DIRECT);
    let run = |submission: u64, hangs: Option<u32>| {
        sends(&list, "first", 1);
        sends(&list, "second", 2);
        list.close();
        submitted(&[&list], submission, queues::GRAPHICS);
        runs(&list, hangs, 0);
        let at = written(&list).len();
        assert_eq!(at, 5);
        list.reset();
    };
    run(5, None);
    assert_eq!(BACK.each_ref().map(|n| n.load(Relaxed)), [1, 0]);
    // (The card is gone, and its fences read as reached: the list comes back though it was not through.)
    run(6, Some(2));
    assert_eq!(BACK.each_ref().map(|n| n.load(Relaxed)), [1, 1]);
    sends(&list, "another", 1);
    let said = report();
    assert!(said[0].contains("submission 6, list 0 (1 of 1), 2 pieces of work: 2 begun, 1 ended"), "{said:?}");
    assert_eq!(said[2], "  number 2, dispatch: second: begun, not ended");
    assert_eq!(said.iter().filter(|l| l.contains("submission 5")).count(), 0);
    // One let go of gives its place back once nobody tells of it any more.
    let free = || lock(&Memory::of(DIRECT).unwrap().free).len();
    let before = free();
    drop(list);
    assert_eq!(free(), before);
    LINE.lock().unwrap().clear();
    assert_eq!(free(), before + 1);
}

/// More have begun than are told: those that have not ended come first.
#[test]
fn what_has_not_ended_is_told_before_what_has() {
    if test_card::apart_with(&[("JAXE_CARD_MARKS", "1")]) {
        return;
    }
    let list = open(stand_in::install(), DIRECT);
    (1..=90).for_each(|x| sends(&list, "a program", x));
    list.close();
    submitted(&[&list], 1, queues::GRAPHICS);
    let lines = |hangs, more| {
        runs(&list, Some(hangs), more);
        let said = told(&lock(&LINE)[0], "graphics");
        (said[1].split(',').next().unwrap().to_owned(), said.len() - 1, said[0].rsplit("; ").next().unwrap().to_owned())
    };
    assert_eq!(lines(90, 0), ("  number 81".into(), 10, "one has begun and not ended".into()));
    let words = list.marks.cell.get().unwrap().as_ref().unwrap().words();
    words[1].store(0, Relaxed);
    assert_eq!(lines(20, 15), ("  number 20".into(), 16, "16 have begun and not ended".into()));
    words[1].store(0, Relaxed);
    assert_eq!(lines(10, 80), ("  number 27".into(), 64, "81 have begun and not ended".into()));
    for (begun, ended, stands) in [
        (0, 0, "nothing of it has begun"),
        (7, 7, "it stands behind number 7, in what has no mark"),
        (90, 90, "all of it ended, it stands behind the last one"),
    ] {
        words[0].store(begun, Relaxed);
        words[1].store(ended, Relaxed);
        assert!(told(&lock(&LINE)[0], "graphics")[0].ends_with(stands), "{stands}");
    }
}

/// The title's dispatches, direct and indirect, lie between the two marks.
#[test]
fn every_dispatch_of_the_titles_is_marked() {
    let draw = include_str!("../draw.rs");
    let parts: Vec<&str> = draw.split("cardmarks::dispatch(").skip(1).map(|p| p.split_once("cardmarks::dispatched(").unwrap().0).collect();
    let count = |part: &str, call: &str| part.matches(call).count();
    assert_eq!(parts.len(), 2);
    let direct = parts.iter().map(|p| count(p, ".Dispatch(")).max().unwrap();
    let indirect = parts.iter().map(|p| count(p, ".ExecuteIndirect(")).max().unwrap();
    assert_eq!((direct, indirect), (3, 2));
}

/// On a card: what it writes into memory of ours, of a list that ends. With `JAXE_TEST_HANG=1`, in a process of its
/// own, a program that never ends: Windows takes the card back after some seconds, and the log names it.
#[test]
#[ignore = "isolated D3D12 device, and with JAXE_TEST_HANG=1 a card that may be lost for a moment"]
fn a_card_writes_down_how_far_it_came() {
    use crate::rt::{RootShape, pass as shader};
    const WAITS: &str = "globallycoherent RWByteAddressBuffer b : register(u0);\n[numthreads(1, 1, 1)] void main() {\n    \
                         uint was;\n    do { b.InterlockedAdd(4, 1, was); } while (b.Load(0) == 0);\n}\n";
    const NAME: &str = "cardmarks::tests::a_card_writes_down_how_far_it_came";
    const CHILD: &str = "JAXE_TEST_MARKS";
    let Ok(child) = std::env::var(CHILD) else {
        let run = |what: &str| {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "--nocapture", NAME])
                .envs([(CHILD, what), ("JAXE_CARD_MARKS", "1"), ("JAXE_LOG", "info"), ("NO_COLOR", "1")])
                .output()
                .unwrap();
            let log = [&out.stdout, &out.stderr].map(|b| String::from_utf8_lossy(b)).concat();
            log.lines().filter(|l| l.contains("card marks") || l.contains("  number ")).for_each(|l| println!("{l}"));
            assert!(out.status.success(), "{log}");
            log
        };
        assert_eq!(run("ends").matches("the card wrote [2, 2, 1]").count(), 2);
        if std::env::var("JAXE_TEST_HANG").is_ok_and(|v| v == "1") {
            assert!(run("hangs").contains("  number 2, dispatch: endless: begun, not ended"));
        }
        return;
    };
    jaxe_core::logging::init();
    let host = crate::host::host().unwrap();
    let device = &host.device;
    let program = shader(device, "waits", WAITS, &RootShape { constants: 1, srvs: 0, uavs: 1 }).unwrap();
    let word = host.uav_buffer(crate::hostmem::Pool::Diagnostics, 256).unwrap();
    let (up, data) = host.upload_buffer(crate::hostmem::Pool::Diagnostics, 256).unwrap();
    for (kind, of, queue) in [
        (COMPUTE, D3D12_COMMAND_LIST_TYPE_COMPUTE, queues::COMPUTE),
        (DIRECT, D3D12_COMMAND_LIST_TYPE_DIRECT, queues::GRAPHICS),
    ] {
        let list = open(host, kind);
        // A program ends once its word is not 0, which nobody writes while it runs.
        let sends = |name: &'static str, go: u32| {
            // SAFETY: an open list, and buffers that live until it has run.
            unsafe {
                data.cast::<u32>().add(16 * go as usize).write_volatile(go);
                let moved = |a, b| list.list.ResourceBarrier(&[crate::host::transition(&word, a, b)]);
                moved(D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_COPY_DEST);
                list.list.CopyBufferRegion(&word, 0, &up, 64 * u64::from(go), 4);
                moved(D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                list.list.SetComputeRootSignature(&program.root);
                list.list.SetPipelineState(&program.pso);
                list.list.SetComputeRootUnorderedAccessView(1, word.GetGPUVirtualAddress());
                begin(&list, "dispatch", name, Open::Pass);
                list.list.Dispatch(1, 1, 1);
                end(&list, |_| true);
                moved(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
            }
        };
        sends("first", 1);
        sends(if child == "hangs" { "endless" } else { "last" }, u32::from(child != "hangs"));
        list.close();
        // SAFETY: a queue, a fence and a closed list of this test's.
        let removed = unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC { Type: of, ..Default::default() };
            let (own, fence): (ID3D12CommandQueue, ID3D12Fence) =
                (device.CreateCommandQueue(&desc).unwrap(), device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap());
            submitted(&[&list], 1, queue);
            own.ExecuteCommandLists(&[Some(list.list.cast().unwrap())]);
            own.Signal(&fence, 1).unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
            while fence.GetCompletedValue() == 0 && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            device.GetDeviceRemovedReason().err()
        };
        let came = lock(&list.marks.now).as_ref().unwrap().kept.came();
        println!("card marks, {} queue: the card wrote {came:?}, and is there: {removed:?}", queues::name(queue));
        if child == "hangs" {
            assert_eq!((came, removed.is_some()), ([2, 1, 0], true));
            return crate::host::log_removal_context();
        }
        assert_eq!((came, removed), ([2, 2, 1], None));
    }
}
