use super::*;
use std::env;

#[test]
fn the_count_leaves_two_processors_and_is_never_below_that_of_play() {
    const GB: u64 = 1 << 30;
    let auto = |logical, ram, play| count(logical, ram, play, Some(" Auto "));
    // What the launcher asks for in play on Ryzens of 4, 6 and 8 cores, and the
    // engine's own on 32 threads.
    for (logical, play, held) in [(8, 2, 6), (12, 4, 10), (16, 5, 14), (32, 24, 24), (4, 2, 2)] {
        assert_eq!(auto(logical, 32 * GB, play), held, "{logical} threads");
        for off in [None, Some(""), Some("no"), Some("-1")] {
            assert_eq!(
                count(logical, 32 * GB, play, off),
                play,
                "{off:?} on {logical} threads"
            );
        }
    }
    // As Windows gives them: 24, 16, 12 and 8 GB, and no answer.
    let less = [24 * GB - 1, 16 * GB - (300 << 20), 12 * GB - 1, 8 * GB, 0];
    assert_eq!(less.map(|ram| auto(16, ram, 5)), [12, 8, 5, 5, 5]);
    assert_eq!(less.map(|ram| auto(8, ram, 2)), [6, 6, 4, 4, 4]);
    assert_eq!(count(16, 0, 5, Some("9")), 9);
    assert_eq!(count(16, 0, 5, Some("1")), 5, "not fewer than in play");
    assert_eq!(count(16, 0, 5, Some("999")), 32);
    // On a PC whose processors cannot be counted.
    assert_eq!(auto(1, 32 * GB, 1), 1);
}

fn until(mut done: impl FnMut() -> bool) -> bool {
    let began = Instant::now();
    while !done() {
        if began.elapsed() > Duration::from_secs(20) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// `count` compute pipelines the title creates, whose translation takes until the
/// answer is dropped.
pub(in crate::pipeline::make) fn slow(name: &str, count: usize) -> std::sync::mpsc::Sender<()> {
    let (open, shut) = std::sync::mpsc::channel::<()>();
    let shut = Arc::new(Mutex::new(shut));
    let all: Vec<_> = (0..count)
        .map(|n| crate::pipeline::shader("compute", format!("{name} {n}").as_bytes()))
        .collect();
    for shader in all.iter().cloned() {
        let shut = shut.clone();
        let (entered, started) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            shader.translated.get_or_init(|| {
                entered.send(()).unwrap();
                let _ = shut.lock().unwrap().recv();
                None
            });
        });
        started.recv().unwrap();
    }
    for shader in all {
        created(Pending::new(vec![shader], None));
    }
    open
}

/// The title's own order: its creations at the menu, the menu let go, creations in
/// play, and those behind the loading screen.
#[test]
fn the_others_work_at_the_menu_and_behind_the_loading_screen_only() {
    const CHILD: &str = "BUNT_TEST_HELD_WORKERS";
    let Ok(more) = env::var(CHILD) else {
        for (asked, more) in [(Some("6"), "6"), (None, "2")] {
            let mut child = std::process::Command::new(env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "pipeline::make::held::tests::the_others_work_at_the_menu_and_behind_the_loading_screen_only",
                    "--nocapture",
                ])
                .env(CHILD, more)
                .env("BUNT_PRELOAD_THREADS", "2")
                .env("BUNT_PRELOAD", "1")
                .env_remove("BUNT_PRELOAD_THREADS_HELD");
            if let Some(asked) = asked {
                child.env("BUNT_PRELOAD_THREADS_HELD", asked);
            }
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && log.contains("1 passed"),
                "{asked:?}: {log}"
            );
        }
        return;
    };
    let more: u64 = more.parse().unwrap();
    // (Without the driver a worker can be seen at work only at a translation.)
    let at_work = |expected: u64| {
        until(|| BUSY.load(Ordering::Relaxed) == expected);
        // Those that must not begin would by then.
        std::thread::sleep(Duration::from_millis(150));
        BUSY.load(Ordering::Relaxed)
    };
    let open = slow("at the menu", 8);
    assert!(holding_input());
    assert_eq!(at_work(more), more, "at the menu");
    // As at its limit, with all of it still queued.
    HOLD.store(false, Ordering::Release);
    drop(open);
    assert!(until(|| waiting() == 0), "what was begun is finished");
    let open = slow("in play", 8);
    assert_eq!(at_work(2), 2, "in play");
    assert_eq!(working(), 2);
    std::thread::scope(|scope| {
        let title = scope.spawn(wait_until_all_made);
        assert_eq!(at_work(more), more, "behind the loading screen");
        assert!(!title.is_finished());
        drop(open);
    });
    assert_eq!(waiting(), 0);
    // Now some that do not work in play stand where new work is waited for. A wake
    // that comes to one of them must not be lost.
    for n in 0..40 {
        drop(slow(&format!("one after another {n}"), 1));
        assert!(until(|| waiting() == 0), "nobody took number {n}");
    }
}

/// The preparation without a title has them from the first moment.
#[test]
fn an_offline_preparation_has_all_of_them() {
    const CHILD: &str = "BUNT_TEST_HELD_OFFLINE";
    if env::var_os(CHILD).is_none() {
        let out = std::process::Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "pipeline::make::held::tests::an_offline_preparation_has_all_of_them",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("BUNT_PRELOAD_THREADS", "2")
            .env("BUNT_PRELOAD_THREADS_HELD", "5")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && log.contains("1 passed"), "{log}");
        return;
    }
    let dir = env::temp_dir().join(format!("bunt-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let names: Vec<String> = (0..64).map(|n| format!("offline {n}")).collect();
    let records: Vec<_> = names.iter().map(|name| (name.as_str(), 1)).collect();
    startup_tests::earlier_run(&dir, &records);
    crate::pipeline::use_pipeline_cache(dir.clone());
    assert_eq!(precompile(), Ok(64));
    assert_eq!(WORKERS.load(Ordering::Relaxed), 5);
    std::fs::remove_dir_all(dir).unwrap();
}
