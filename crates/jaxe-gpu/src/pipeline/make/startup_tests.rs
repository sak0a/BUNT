//! Run each case in a fresh process. Only the recorded input is shared.
use super::*;
use crate::pipeline::{self, created};
use std::{env, fs, path::PathBuf, ptr::null, thread};

#[test]
fn menu_drain_overlaps_discovery_but_restarts_after_new_jobs() {
    let ms = Duration::from_millis;
    let mut drain = MenuDrain::default();
    let done = |n| Batch::new(true, (2, 2), (n, n));
    assert!(!drain.settled(ms(500), done(1)));
    assert!(!drain.settled(ms(1000), done(1)));
    assert!(!drain.settled(ms(3000), Batch::new(false, (0, 0), (0, 0))));
    assert!(!drain.settled(ms(4300), Batch::new(true, (1, 2), (2, 2))));
    assert!(!drain.settled(ms(5000), Batch::new(true, (2, 2), (2, 3))));
    assert!(!drain.settled(ms(6000), done(3)));
    assert!(!drain.settled(ms(6300), done(4)));
    assert!(!drain.settled(ms(6500), done(4)));
    assert!(drain.settled(ms(6550), done(4)));
}

fn until(ready: impl Fn() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(15));
        thread::sleep(Duration::from_millis(20));
    }
}

// Use a small private selection of mesh records. Inject the memory reading
// without exhausting system commit. A real D3D12 build must satisfy each draw.
#[test]
#[ignore = "D3D12 mesh support, JAXE_TEST_SHADER_LIST and JAXE_TEST_MESH_LIST"]
fn deferred_mesh_warmups_build_on_first_draw() {
    let dir = env::temp_dir().join(format!("jaxe-mesh-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::copy(
        env::var_os("JAXE_TEST_MESH_LIST").unwrap(),
        dir.join("created-pipelines.bin"),
    )
    .unwrap();
    crate::shader_replace::open().unwrap();
    crate::shader_cache::use_shader_cache(dir.join("translations"));
    pipeline::use_pipeline_cache(dir.clone());
    let host = crate::host::host().expect("D3D12 host");
    if host.is_amd() {
        assert_eq!(nvidia_mesh_headroom(), None);
    }
    let bytes = fs::read(env::var_os("JAXE_TEST_SHADER_LIST").unwrap()).unwrap();
    let mut list = created::ListedShaders::new(&bytes);
    let records = created::list();
    assert!(!records.is_empty());
    eprintln!(
        "{} mesh pipelines on {}",
        records.len(),
        host.adapter_name()
    );
    for record in records {
        assert!(record.shaders.iter().any(|(stage, _)| *stage == "mesh"));
        let shaders = record
            .shaders
            .iter()
            .map(|(stage, hash)| list.resolve(stage, hash).unwrap())
            .collect();
        let p = Arc::new(Pending::new(shaders, record.graphics()));
        p.queue_state.store(MAKING, Ordering::Relaxed);
        let before = pipeline::blobs::MADE.load(Ordering::Relaxed);
        p.make_with_headroom(Some(&p), || Some(37 << 20));
        assert_eq!(pipeline::blobs::MADE.load(Ordering::Relaxed), before);
        assert!(p.made.get().is_none() && p.warmed.load(Ordering::Relaxed));
        let _ = ready(&p);
        until(|| p.made.get().is_some());
        assert!(ready(&p).is_some(), "failed mesh draw {}", p.key());
        assert!(pipeline::blobs::MADE.load(Ordering::Relaxed) > before);
    }
    until(|| waiting() == 0);
    pipeline::blobs::end();
    fs::remove_dir_all(dir).unwrap();
}

fn create(shader: &Shader) -> crate::object::This {
    let desc = pipeline::ComputeHead {
        root: null(),
        stage: pipeline::Bytecode {
            code: shader.container.as_ptr(),
            size: shader.container.len(),
        },
    };
    let mut out = null();
    assert_eq!(
        pipeline::create_compute(null(), &desc, &pipeline::PIPELINE_IIDS[0], &mut out),
        0
    );
    assert!(!out.is_null());
    out
}

#[test]
#[ignore = "D3D12 and JAXE_TEST_SHADER_LIST pointing to a private created-shaders.bin"]
fn menu_preparation_and_first_dispatch() {
    let Ok(case) = env::var("JAXE_TEST_STARTUP_CASE") else {
        for case in ["blocked", "lazy", "eager", "delay", "strict", "slow", "first-load", "stalled"] {
            let result = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "pipeline::make::startup_tests::menu_preparation_and_first_dispatch",
                    "--nocapture",
                ])
                .env("JAXE_TEST_STARTUP_CASE", case)
                .env_remove("JAXE_DRIVE_BENCH")
                .env("JAXE_COMPUTE_ALL", "0")
                .env("JAXE_PREWARM_WAITS", "1")
                .env("JAXE_PRELOAD", "1")
                .env("JAXE_PRELOAD_THREADS", "24")
                .env(
                    "JAXE_HOLD_MAX_S",
                    if matches!(case, "delay" | "strict") {
                        "1"
                    } else {
                        "120"
                    },
                )
                .env(
                    "JAXE_STRICT_SHADERS",
                    if case == "strict" { "1" } else { "0" },
                )
                .env(
                    "JAXE_LAZY_COMPUTE",
                    if matches!(case, "lazy" | "slow" | "first-load" | "stalled") { "1" } else { "0" },
                )
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&result.stdout);
            eprintln!("{case} {log}{}", String::from_utf8_lossy(&result.stderr));
            assert!(result.status.success() && log.contains("1 passed"));
        }
        return;
    };
    let dir = env::temp_dir().join(format!("jaxe-startup-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let cache = dir.join("translations");
    crate::shader_replace::open().unwrap();
    crate::shader_cache::use_shader_cache(cache.clone());
    pipeline::use_pipeline_cache(dir.clone());
    let host = crate::host::host().expect("D3D12 host");
    eprintln!("{case} on {}", host.adapter_name());
    static HEARTBEAT_SLOT: AtomicU64 = AtomicU64::new(0);
    feed_watchdog_at(std::ptr::addr_of!(HEARTBEAT_SLOT) as usize);
    let bytes = fs::read(PathBuf::from(env::var_os("JAXE_TEST_SHADER_LIST").unwrap())).unwrap();
    let mut list = created::ListedShaders::new(&bytes);
    let first = list.resolve("compute", "022eb4531da1421b").unwrap();
    let later = list.resolve("compute", "982f3cccd5c04294").unwrap();
    if case == "stalled" {
        // Hold translation through a foreground wait. No GPU submission or
        // normal cache shutdown may be needed to save this slow key.
        // Exercise the bounded graphics ranking alongside the real compute
        // wait, with the largest burst size seen in #32.
        for n in 0..156 {
            pipeline::wait_rank::note(&format!("{n:032x}"), 250_000 + n);
        }
        let key = Pending::new(vec![later.clone()], None).key;
        let shader = later.clone();
        let (entered, started) = std::sync::mpsc::channel();
        let held = thread::spawn(move || {
            shader.translated.get_or_init(|| {
                entered.send(()).unwrap();
                until(|| IN_WAIT.load(Ordering::Relaxed) != 0);
                thread::sleep(Duration::from_millis(5_100));
                Some(pipeline::translate(&shader, false).unwrap())
            });
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let obj = create(&later);
        assert!(pipeline::published_host(obj).is_none());
        assert!(pipeline::host_pipeline(obj).is_some());
        held.join().unwrap();
        let path = dir.join("slow-compute-keys.txt");
        until(|| fs::read_to_string(&path).is_ok_and(|s| s.lines().any(|k| k == key)));
        let scores = fs::read_to_string(dir.join("graphics-waits-v1.txt")).unwrap();
        assert_eq!(scores.lines().count(), 128);
        assert!(scores.contains(&format!("{:032x} 250155", 155)));
        assert!(!scores.contains(&format!("{:032x} 250000", 0)));
        pipeline::blobs::end();
        fs::remove_dir_all(dir).unwrap();
        return;
    }
    if case == "first-load" {
        // The two consecutive waits in #32 on a first install. No cache,
        // recorded opening or shader list has been provided to the engine.
        let mut objects = Vec::new();
        for (hash, key) in [
            ("0a12de46c4d5db08", "dd53f91a785cab219aa59e528815667e"),
            ("d1934235b4c1a802", "0002de32eb160820dc1658b25b67dd56"),
        ] {
            let shader = list.resolve("compute", hash).unwrap();
            assert_eq!(Pending::new(vec![shader.clone()], None).key(), key);
            objects.push(create(&shader));
        }
        let other = create(&later);
        until(|| LISTED_QUEUED.load(Ordering::Acquire));
        until(pipeline::ready_for_benchmark);
        for obj in objects {
            assert!(pipeline::published_host(obj).is_some(), "late first load");
            assert!(pipeline::host_pipeline(obj).is_some());
        }
        assert!(pipeline::published_host(other).is_none());
        assert!(pipeline::host_pipeline(other).is_some());
        pipeline::blobs::end();
        fs::remove_dir_all(dir).unwrap();
        return;
    }
    if case == "slow" {
        let p = Pending::new(vec![later.clone()], None);
        fs::write(dir.join("slow-compute-keys.txt"), p.key()).unwrap();
    }
    if matches!(case.as_str(), "lazy" | "eager" | "slow") {
        for shader in [&first, &later] {
            let p = Pending::new(vec![shader.clone()], None);
            let mut record = created::Record::new(false);
            record.shader(shader);
            created::note(p.key(), &record, &p.shaders);
            if Arc::ptr_eq(shader, &first) {
                created::note_used(p.key());
            }
        }
        created::save().unwrap().unwrap();
    }
    if case == "blocked" {
        // A valid root with unwritable shards fails *after* successful translation.
        for n in 0..256 {
            fs::write(cache.join(format!("{n:02x}")), b"occupied").unwrap();
        }
    }
    let (release, wait) = std::sync::mpsc::channel();
    let delayed = matches!(case.as_str(), "delay" | "strict");
    if delayed {
        let shader = first.clone();
        let (entered, started) = std::sync::mpsc::channel();
        thread::spawn(move || {
            shader.translated.get_or_init(|| {
                entered.send(()).unwrap();
                wait.recv().unwrap();
                Some(pipeline::translate(&shader, false).unwrap())
            });
        });
        started.recv().unwrap();
    }
    let obj = create(&first);
    assert!(pipeline::holding_input());
    until(|| LISTED_QUEUED.load(Ordering::Acquire));
    if delayed {
        until(|| BUSY.load(Ordering::Relaxed) > 0);
        thread::sleep(Duration::from_secs(2));
        assert_eq!(waiting(), 1);
        assert_eq!(pipeline::holding_input(), case == "strict");
        assert!(!pipeline::ready_for_benchmark());
        release.send(()).unwrap();
    }
    until(pipeline::ready_for_benchmark);
    assert_eq!(WORKERS.load(Ordering::Relaxed), 24);
    assert!(pipeline::host_pipeline(obj).is_some());
    if matches!(case.as_str(), "lazy" | "eager" | "slow") {
        assert_eq!(later.translated.get().is_none(), case == "lazy");
        let obj = create(&later);
        if case == "slow" {
            assert!(pipeline::published_host(obj).is_some());
        }
        assert!(pipeline::host_pipeline(obj).is_some());
    }
    if case == "blocked" {
        assert_eq!(crate::shader_cache::counts(), (0, 1));
        assert!(pipeline::host_pipeline(create(&first)).is_some());
    }
    pipeline::blobs::end();
    fs::remove_dir_all(dir).unwrap();
}

/// What a run before left in the cache folder: `records` as the title created
/// them, each a pixel program drawing to `targets` colour targets, and the usage
/// lists. Their containers hold no programs, so nothing here needs a device.
fn earlier_run(dir: &std::path::Path, records: &[(&str, u32)]) -> Vec<String> {
    let framed = |tag: &[u8], bodies: &[Vec<u8>]| {
        let mut file = tag.to_vec();
        for body in bodies {
            file.extend((body.len() as u32).to_le_bytes());
            file.extend(body);
        }
        file
    };
    let container = |name: &str| {
        let mut bytes = [&b"DXBC"[..], &[0; 28], name.as_bytes()].concat();
        let len = bytes.len() as u32;
        bytes[24..28].copy_from_slice(&len.to_le_bytes());
        bytes
    };
    let mut bodies = Vec::new();
    for (name, targets) in records {
        let shader = pipeline::shader("pixel", &container(name));
        let _ = shader.translated.set(None);
        let _ = shader.quad.set(None);
        let hash = u64::from_str_radix(&shader.hash, 16).unwrap();
        // One shader, a stream, and in it the target formats.
        let mut body = vec![1, 1];
        body.extend(hash.to_le_bytes());
        body.push(1);
        body.extend([15u32, 36].map(u32::to_le_bytes).concat());
        for i in 0..8 {
            body.extend(if i < *targets { 28u32 } else { 0 }.to_le_bytes());
        }
        body.extend(targets.to_le_bytes());
        bodies.push(body);
    }
    let list = framed(b"VICPSOS1", &bodies);
    fs::write(dir.join("created-pipelines.bin"), &list).unwrap();
    let containers: Vec<_> = records.iter().map(|(name, _)| container(name)).collect();
    fs::write(dir.join("created-shaders.bin"), framed(b"VICPSHD1", &containers)).unwrap();
    created::parse(&list).0.iter().map(created::Listed::key).collect()
}

/// A quad mask variant is a pipeline and a pixel program of its own. A draw that
/// asked for one is written down with it, but nothing made it again: not the next
/// start, and not the offline preparation after an update.
#[test]
fn quad_variants_drawn_before_are_made_again_and_no_others() {
    const CHILD: &str = "JAXE_TEST_QUAD_START";
    let Ok(case) = env::var(CHILD) else {
        for case in ["play", "offline", "new folder"] {
            let out = std::process::Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "pipeline::make::startup_tests::quad_variants_drawn_before_are_made_again_and_no_others",
                ])
                .env(CHILD, case)
                .env("JAXE_PRELOAD_THREADS", "2")
                .env_remove("JAXE_QUAD_PREWARM")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && log.contains("1 passed"), "{case}: {log}");
        }
        return;
    };
    let dir = env::temp_dir().join(format!("jaxe-quads-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let keys = earlier_run(&dir, &[("faded", 6), ("same targets", 6), ("other", 1)]);
    fs::write(dir.join("quad-pipelines.txt"), format!("{}\n", keys[0])).unwrap();
    let drawn = [keys[0].clone(), quad_key(&keys[0]), keys[1].clone()];
    fs::write(dir.join("drawn-pipelines.txt"), drawn.join("\n") + "\n").unwrap();
    let dir = if case == "new folder" {
        // The same history, taken over: the start is that of the old folder.
        let new = dir.join("new cache/pipelines");
        let taken = pipeline::take_lists(&dir, new.parent().unwrap()).unwrap();
        assert_eq!((taken.created, taken.quads, taken.drawn), (3, 1, 3));
        new
    } else {
        dir
    };
    pipeline::use_pipeline_cache(dir.clone());
    if case == "offline" {
        // (Nothing here can be created, which is no failure of the driver.)
        assert_eq!(precompile(None), Ok(4));
    } else {
        let shader = pipeline::shader("compute", b"the title's first");
        let _ = shader.translated.set(None);
        super::created(Pending::new(vec![shader], None));
        until(|| LISTED_QUEUED.load(Ordering::Acquire) && waiting() == 0);
    }
    let made = |key: &str| {
        let shared = SHARED.lock().unwrap();
        shared.as_ref().unwrap().get(key).map(|p| p.made.get().is_some())
    };
    assert!(keys.iter().all(|k| made(k) == Some(true)), "the control: what the list names");
    assert_eq!(made(&quad_key(&keys[0])), Some(true), "the variant a draw asked for");
    assert_eq!([&keys[1], &keys[2]].map(|k| made(&quad_key(k))), [None; 2]);
    // What play finds ready: those an earlier run drew, and not the third.
    let ready: Vec<_> = drawn.iter().chain([&keys[2]]).map(|k| listed_as_drawn(k)).collect();
    assert_eq!(ready, [true, true, true, false]);
    fs::remove_dir_all(dir).unwrap();
}

/// The offline check's sample makes some of what the list names, from all over it.
#[test]
fn the_offline_checks_sample_is_a_part_of_the_list() {
    const CHILD: &str = "JAXE_TEST_SAMPLE_START";
    let Ok(case) = env::var(CHILD) else {
        for (case, role) in [("whole", ""), ("sample", "sample")] {
            let out = std::process::Command::new(env::current_exe().unwrap())
                .args(["--exact", "pipeline::make::startup_tests::the_offline_checks_sample_is_a_part_of_the_list"])
                .env(CHILD, case)
                .env("JAXE_PRECOMPILE_ROLE", role)
                .env("JAXE_PRELOAD_THREADS", "2")
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success() && log.contains("1 passed"), "{case}: {log}");
        }
        return;
    };
    let dir = env::temp_dir().join(format!("jaxe-sample-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let names: Vec<String> = (0..400).map(|i| format!("pipeline {i}")).collect();
    let all: Vec<_> = names.iter().map(|name| (name.as_str(), 6)).collect();
    assert_eq!(earlier_run(&dir, &all).len(), 400);
    pipeline::use_pipeline_cache(dir.clone());
    let made = precompile(None).unwrap();
    if case == "whole" {
        assert_eq!(made, 400);
    } else {
        // One in four, by the keys.
        assert!((60..=140).contains(&made), "{made}");
    }
    fs::remove_dir_all(dir).unwrap();
}
