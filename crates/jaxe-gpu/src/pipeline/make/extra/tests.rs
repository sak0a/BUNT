use super::*;

fn compute(name: &str) -> Arc<Pending> {
    let shader = crate::pipeline::shader("compute", name.as_bytes());
    Arc::new(Pending::with_key(vec![shader], None, name.into()))
}

fn take(queue: &mut Queue, may: bool) -> Option<Arc<Pending>> {
    match queue.pop_extra(0, || may) {
        Taken::Work(p, why) => {
            assert_eq!(why, Why::Known);
            Some(p)
        }
        Taken::Later => {
            assert!(!may);
            None
        }
        Taken::Nothing => None,
    }
}

#[test]
fn a_background_pipeline_comes_after_everything_queued_and_in_no_count() {
    let mut queue = Queue::new();
    let [extra, listed, warm] = ["extra 1", "listed 1", "warm 1"].map(compute);
    warm.lazy.store(true, Ordering::Relaxed);
    queue.extra.waiting.push_back((extra.clone(), Why::Known));
    assert_eq!(queue.push(&warm, QUEUED), Some(true));
    assert_eq!(queue.push(&listed, QUEUED), Some(true));
    for first in [&listed, &warm] {
        assert!(matches!(queue.pop(0), Some(Work::Pipeline(p)) if Arc::ptr_eq(&p, first)));
    }
    assert!(
        queue.pop(0).is_none(),
        "the queue itself never hands it out"
    );
    // It stands as not queued: what waits for the queue to be empty does not see it.
    assert_eq!(extra.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
    assert!(matches!(queue.pop_extra(0, || false), Taken::Later));
    let got = take(&mut queue, true).unwrap();
    assert!(Arc::ptr_eq(&got, &extra));
    assert_eq!(extra.queue_state.load(Ordering::Relaxed), MAKING);
    assert_eq!(queue.extra_done().map(|(done, _)| done), Some(1));
    assert!(matches!(queue.pop_extra(0, || true), Taken::Nothing));
}

#[test]
fn one_the_title_wants_is_left_to_the_title() {
    let mut queue = Queue::new();
    let all = ["created", "drawn with", "made", "released", "waiting"]
        .map(|n| compute(&format!("extra {n}")));
    let [created, drawn, made, released, waiting] = &all;
    queue
        .extra
        .waiting
        .extend(all.iter().cloned().map(|p| (p, Why::Known)));
    assert_eq!(queue.push(created, QUEUED), Some(true), "new to the queue");
    assert_eq!(queue.push(drawn, REQUESTED), Some(true));
    assert!(made.made.set(None).is_ok());
    released.warmed.store(true, Ordering::Relaxed);
    assert!(Arc::ptr_eq(&take(&mut queue, true).unwrap(), waiting));
    assert!(take(&mut queue, true).is_none());
    // The queue still has both, once each.
    assert!(matches!(queue.pop(0), Some(Work::Pipeline(p)) if Arc::ptr_eq(&p, drawn)));
    assert!(matches!(queue.pop(0), Some(Work::Pipeline(p)) if Arc::ptr_eq(&p, created)));
}

/// A draw that asks while a worker makes one in the background waits for that
/// worker and keeps the pipeline. It neither makes a second nor queues it.
#[test]
fn a_draw_joins_the_worker_that_makes_it() {
    let mut queue = Queue::new();
    let p = compute("extra joined");
    queue.extra.waiting.push_back((p.clone(), Why::Known));
    take(&mut queue, true).unwrap();
    assert_eq!(queue.push(&p, REQUESTED), None);
    assert!(!claim_pending(&p, true));
}

#[test]
fn the_world_leaves_the_shipped_list_to_the_next_start_and_the_drivers_cache_its_turn() {
    let mut queue = Queue::new();
    let [known, lost] = ["extra known", "extra lost"].map(compute);
    queue.extra.began = Some(Instant::now());
    queue.extra.waiting.push_back((known.clone(), Why::Known));
    queue.extra.waiting.push_back((lost.clone(), Why::Fill));
    assert_eq!(queue.extra.put_off(), 1);
    assert_eq!(known.queue_state.load(Ordering::Relaxed), NOT_QUEUED, "a draw makes it as any");
    let Taken::Work(p, Why::Fill) = queue.pop_extra(0, || true) else {
        panic!("behind the list")
    };
    assert!(Arc::ptr_eq(&p, &lost));
    // One that runs still ends and says what was made.
    queue.extra.waiting.push_back((known, Why::Known));
    assert_eq!(queue.extra.put_off(), 1);
    assert!(queue.extra_done().is_some());
    assert!(matches!(queue.pop_extra(0, || true), Taken::Nothing));
    assert_eq!(queue.extra.put_off(), 0);
}

#[test]
fn play_leaves_the_title_its_processor_its_driver_calls_and_its_memory() {
    let plenty = Some(16 << 30);
    for (workers, menu, world) in [
        (1, 1, 0),
        (2, 1, 0),
        (3, 1, 0),
        (4, 2, 2),
        (8, 6, 2),
        // As many as the driver takes at once, less two.
        (24, 6, 2),
        (64, 6, 2),
    ] {
        assert_eq!(
            room(workers, false, false, plenty),
            menu,
            "{workers} at the menu"
        );
        assert_eq!(
            room(workers, true, false, plenty),
            world,
            "{workers} in the world"
        );
        assert_eq!(room(workers, true, false, None), world, "memory not known");
        for in_world in [false, true] {
            assert_eq!(room(workers, in_world, true, plenty), 0, "the title waits");
            assert_eq!(room(workers, in_world, false, Some(MEMORY_FLOOR - 1)), 0);
        }
    }
    assert_eq!(room(8, true, false, Some(MEMORY_FLOOR)), 2);
}

#[test]
fn for_the_driver_one_that_was_let_go_is_made_again_unless_the_title_has_it() {
    let mut queue = Queue::new();
    let [gone, drawn] = ["extra let go", "extra let go, drawn"].map(compute);
    for p in [&gone, &drawn] {
        p.warmed.store(true, Ordering::Relaxed);
        queue.extra.waiting.push_back((p.clone(), Why::Known));
        queue.extra.waiting.push_back((p.clone(), Why::Fill));
    }
    drawn.queue_state.store(MAKING, Ordering::Relaxed);
    let Taken::Work(p, Why::Fill) = queue.pop_extra(0, || true) else {
        panic!("made again")
    };
    assert!(Arc::ptr_eq(&p, &gone));
    assert!(matches!(queue.pop_extra(0, || true), Taken::Nothing));
}

/// A new install and the start after it, with no device: the lane, the workers
/// and the counts that the menu and the loading screen wait for.
#[test]
fn the_shipped_ones_hold_up_neither_the_menu_nor_the_loading_screen() {
    const CHILD: &str = "JAXE_TEST_EXTRA_LANE";
    if std::env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pipeline::make::extra::tests::the_shipped_ones_hold_up_neither_the_menu_nor_the_loading_screen",
            ])
            .env(CHILD, "1")
            .env("JAXE_PRELOAD_THREADS", "4")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    crate::host::test_card::none();
    let record = |name: &str| {
        let shader = crate::pipeline::shader("compute", name.as_bytes());
        // A program that does not translate, so each ends refused with no device.
        let _ = shader.translated.set(None);
        let hash = u64::from_str_radix(&shader.hash, 16).unwrap().to_le_bytes();
        let body = [&[1, 5][..], &hash, &[0]].concat();
        let file = [&b"VICPSOS1"[..], &(body.len() as u32).to_le_bytes(), &body].concat();
        (
            vec![shader],
            crate::pipeline::created::parse(&file).0.remove(0),
        )
    };
    assert_eq!(
        add(vec![record("lane a"), record("lane b"), record("lane a")]),
        3
    );
    let start = Instant::now();
    let left = || {
        let queue = the_queue().lock().unwrap();
        queue.extra.waiting.len() + queue.extra.running
    };
    while left() != 0 {
        assert!(start.elapsed() < Duration::from_secs(20));
        assert_eq!(waiting(), 0);
        assert_eq!(ENQUEUED.load(Ordering::Relaxed), 0);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!((waiting(), FINISHED.load(Ordering::Relaxed)), (0, 0));
    assert_eq!(BUSY.load(Ordering::Relaxed), 0);
    let p = shared(Pending::new(record("lane a").0, None));
    assert!(matches!(p.made.get(), Some(None)), "made by a worker");
    // Met before: not made twice.
    assert_eq!(add(vec![record("lane a")]), 0);
}

/// The title's first creation on a new install, through the real start: the list
/// is read, waits for its shaders and holds nothing up. Off, it is not read.
#[test]
fn the_start_takes_the_shipped_list_in_unless_it_is_turned_off() {
    const CHILD: &str = "JAXE_TEST_KNOWN_START";
    let Ok(value) = std::env::var(CHILD) else {
        for value in ["", "1", "play", "0", "off"] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "pipeline::make::extra::tests::the_start_takes_the_shipped_list_in_unless_it_is_turned_off",
                ])
                .env(CHILD, value)
                .env("JAXE_PRELOAD_THREADS", "4")
                .env_remove("JAXE_KNOWN_VARIANTS");
            if !value.is_empty() {
                child.env("JAXE_KNOWN_VARIANTS", value);
            }
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && log.contains("1 passed"),
                "{value}: {log}"
            );
        }
        return;
    };
    crate::host::test_card::none();
    let dir = std::env::temp_dir().join(format!("jaxe-known-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::pipeline::use_pipeline_cache(dir.clone());
    let shader = crate::pipeline::shader("compute", b"no program");
    let _ = shader.translated.set(None);
    super::super::created(Pending::new(vec![shader], None));
    assert!(holding_input());
    let start = Instant::now();
    while holding_input() || !LISTED_QUEUED.load(Ordering::Acquire) {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
    let on = !matches!(value.as_str(), "0" | "off");
    assert_eq!(known::left(), if on { 626 } else { 0 });
    assert_eq!((waiting(), idle()), (0, true));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a first draw with a shipped pipeline costs on this PC, made ahead and not.
/// The driver keeps what it compiled between processes, so each arm draws with
/// its own half of the list. Prints both arms and touches no cache of the player.
#[test]
#[ignore = "D3D12 mesh support and JAXE_TEST_SHADER_LIST, a private created-shaders.bin"]
fn a_shipped_pipeline_is_loaded_at_its_first_draw_and_not_compiled() {
    use crate::pipeline::created;
    use std::{env, fs};
    const CHILD: &str = "JAXE_TEST_KNOWN_ARM";
    let Ok(arm) = env::var(CHILD) else {
        for arm in ["0", "1"] {
            let out = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "pipeline::make::extra::tests::a_shipped_pipeline_is_loaded_at_its_first_draw_and_not_compiled",
                    "--nocapture",
                ])
                .env(CHILD, arm)
                .env("JAXE_KNOWN_VARIANTS", arm)
                .env("JAXE_PRELOAD", "1")
                .env_remove("JAXE_DRIVE_BENCH")
                .env_remove("JAXE_STRICT_SHADERS")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            println!("{log}{}", String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && log.contains("1 passed"));
        }
        return;
    };
    let ahead = arm == "1";
    let dir = env::temp_dir().join(format!("jaxe-known-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::copy(
        env::var_os("JAXE_TEST_SHADER_LIST").unwrap(),
        dir.join("created-shaders.bin"),
    )
    .unwrap();
    crate::shader_replace::open().unwrap();
    crate::shader_cache::use_shader_cache(dir.join("translations"));
    crate::pipeline::use_pipeline_cache(dir.clone());
    let host = crate::host::host().expect("D3D12 host");
    static HEART: AtomicU64 = AtomicU64::new(0);
    feed_watchdog_at(std::ptr::addr_of!(HEART) as usize);
    let until = |ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(1800));
            std::thread::sleep(Duration::from_millis(20));
        }
        start.elapsed()
    };
    // The title's first creation starts the list and the hold.
    super::super::created(Pending::new(
        vec![crate::pipeline::shader("compute", b"no program")],
        None,
    ));
    let held = until(&|| LISTED_QUEUED.load(Ordering::Acquire) && !holding_input());
    let still = !idle();
    let made = until(&idle);
    println!(
        "{}, ahead {ahead}: menu held {held:.1?}, background work left then: {still}, done {made:.1?} later, compiled {}",
        host.adapter_name(),
        compiled()
    );
    let bytes = created::container_bytes();
    let found = known::listed(&[], &mut created::ListedShaders::new(&bytes));
    let all = found.len();
    let mut draws = Vec::new();
    for (shaders, record) in found.into_iter().skip(usize::from(ahead)).step_by(2) {
        let p = shared(Pending::from_listed(shaders, record.prepare()));
        // The title translates these at its load, for the material's other states.
        for shader in &p.shaders {
            let _ = shader.translated();
        }
        let start = Instant::now();
        let drawn = ready(&p).is_some();
        draws.push((start.elapsed(), p.built(), drawn));
    }
    draws.sort_by_key(|d| d.0);
    let count = |built| draws.iter().filter(|d| d.1 == built).count();
    println!(
        "ahead {ahead}: {} of {all} drawn with, refused {}, loaded {}, compiled {}, together {:.1?}, median {:.1?}, \
         longest {:.1?}, over 100 ms {}",
        draws.len(),
        draws.iter().filter(|d| !d.2).count(),
        count(blobs::Built::Loaded),
        count(blobs::Built::Compiled),
        draws.iter().map(|d| d.0).sum::<Duration>(),
        draws[draws.len() / 2].0,
        draws[draws.len() - 1].0,
        draws
            .iter()
            .filter(|d| d.0 >= Duration::from_millis(100))
            .count(),
    );
    if ahead {
        assert_eq!(count(blobs::Built::Compiled), 0, "each was on disk");
    } else {
        assert_eq!(compiled(), 0, "none was made ahead");
    }
    crate::pipeline::blobs::end();
    fs::remove_dir_all(dir).unwrap();
}
