use super::*;
use std::cell::RefCell;
use std::fs;

/// A stand-in for the driver's folder, and nothing of the driver's.
struct Folder(PathBuf);
impl Folder {
    fn new(test: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("jaxe-check-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(r"AMD\DxcCache")).unwrap();
        Folder(dir)
    }

    fn dxc(&self) -> PathBuf {
        self.0.join(r"AMD\DxcCache")
    }

    fn file(&self, name: &str, bytes: usize) {
        fs::write(self.dxc().join(name), vec![1; bytes]).unwrap();
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MIB: usize = 1 << 20;

#[test]
fn only_the_files_of_our_name_count() {
    // As found on two PCs with other programs' names.
    assert_eq!(program("clancy.exe"), "6c732161");
    assert_eq!(program("larp.exe"), "66eda424");
    let folder = Folder::new("files");
    let files = Files::of(&folder.dxc(), "clancy.exe");
    assert_eq!(files.held(), (0, 0));
    folder.file("6c732161.71357db9.7deb3888.d874c1e2.0.parc", 700);
    folder.file("6C732161.71357db9.7deb3888.d874c1e2.1.PARC", 30);
    folder.file("66eda424.71357db9.7deb3888.d874c1e2.0.parc", 5000);
    folder.file("6c7321610.71357db9.7deb3888.d874c1e2.0.parc", 5000);
    folder.file("6c732161.txt", 5000);
    assert_eq!(files.held(), (2, 730));
    assert_eq!(
        Files::of(&folder.0.join("none"), "clancy.exe").held(),
        (0, 0)
    );
}

#[test]
fn a_driver_that_writes_nothing_is_told_from_one_that_is_slow_to() {
    let folder = Folder::new("watch");
    let files = || Files::of(&folder.dxc(), "clancy.exe");
    let ours = "6c732161.a.b.c.0.parc";
    let start = Instant::now();
    folder.file(ours, 3 * MIB);
    let mut watch = Watch::on(files());
    // Not before there was enough to write, and then some time.
    assert_eq!(watch.keeps_nothing(ENOUGH - 1, start + 9 * AFTER), None);
    let enough = start + 10 * AFTER;
    assert_eq!(watch.keeps_nothing(ENOUGH, enough), None);
    assert_eq!(watch.keeps_nothing(ENOUGH, enough + AFTER / 2), None);
    assert_eq!(watch.keeps_nothing(ENOUGH, enough + AFTER), Some(true));
    // What another program gets is not ours.
    folder.file("66eda424.a.b.c.0.parc", 9 * MIB);
    folder.file(ours, 3 * MIB + 1000);
    assert_eq!(watch.keeps_nothing(ENOUGH, enough + AFTER), Some(true));
    folder.file("6c732161.a.b.c.1.parc", MIB);
    assert_eq!(watch.keeps_nothing(ENOUGH, enough + AFTER), Some(false));
    // A driver that has no such files: nothing is known, and nothing begun again.
    let other = Folder::new("watch-none");
    let mut watch = Watch::on(Files::of(&other.dxc(), "clancy.exe"));
    assert_eq!(watch.keeps_nothing(ENOUGH, start), None);
    assert_eq!(watch.keeps_nothing(ENOUGH, start + AFTER), Some(false));
}

#[test]
fn a_role_is_the_same_in_the_process_it_is_given_to() {
    let at = UNIX_EPOCH + Duration::from_millis(1_767_000_123_456);
    for role in [
        Role::Plain,
        Role::Pass {
            again: None,
            watched: true,
        },
        Role::Pass {
            again: Some(at),
            watched: false,
        },
        Role::Sample,
        Role::Refill { watched: true },
        Role::Refill { watched: false },
    ] {
        assert_eq!(Role::parse(&role.text()), role, "{}", role.text());
    }
    // Told of a moment a little before, never after: a blob of that moment counts.
    let now = SystemTime::now();
    let role = Role::Pass {
        again: Some(now),
        watched: true,
    };
    let Role::Pass { again, .. } = Role::parse(&role.text()) else {
        panic!("a pass")
    };
    assert!(again.unwrap() <= now);
    for text in ["pass", "pass x y z", "again", "refill"] {
        assert_eq!(Role::parse(text), Role::Plain, "{text}");
    }
}

/// What it has done, and in which order, for each way the driver can be.
#[test]
fn it_begins_again_and_refills_as_often_as_that_can_help() {
    const P: &str = "pass";
    const A: &str = "again";
    const L: &str = "last";
    let go = |others: usize, codes: &[i32]| {
        let (done, mut codes) = (RefCell::new(Vec::new()), codes.iter());
        let run = |role: Role| {
            done.borrow_mut().push(match role {
                Role::Pass {
                    again: None,
                    watched: true,
                } => P,
                Role::Pass {
                    again: Some(_),
                    watched: true,
                } => A,
                Role::Pass { watched: false, .. } => L,
                Role::Sample => "sample",
                Role::Refill { watched: true } => "refill",
                Role::Refill { watched: false } => "last refill",
                Role::Plain => panic!("it is no plain one"),
            });
            Ok(*codes.next().expect("one more was started"))
        };
        let (code, seen) = supervise(|| others, run).unwrap();
        assert!(codes.next().is_none(), "one less was started");
        (done.into_inner(), code, seen)
    };
    let seen = Seen::default();
    let (nothing, without) = (KEEPS_NOTHING, WITHOUT);
    // The driver keeps all of it.
    let kept = Seen {
        kept: Some(true),
        ..Seen::default()
    };
    assert_eq!(go(0, &[0, 0]), (vec![P, "sample"], 0, kept));
    // Nothing of the first process, as beside another one that ended since.
    let once = Seen {
        restarts: 1,
        kept: Some(true),
        ..Seen::default()
    };
    assert_eq!(go(0, &[nothing, 0, 0]), (vec![P, A, "sample"], 0, once));
    // Of none: the third goes through to its end all the same, and that is that.
    let never = Seen {
        restarts: 2,
        kept: Some(false),
        ..Seen::default()
    };
    let all = [nothing, nothing, 0, without];
    assert_eq!(go(0, &all), (vec![P, A, L, "sample"], 0, never));
    // It took it and lost it.
    let refilled = |restarts, kept_then| Seen {
        restarts,
        kept: Some(false),
        refilled: true,
        kept_then,
        ..Seen::default()
    };
    assert_eq!(
        go(0, &[0, without, 0, 0]),
        (
            vec![P, "sample", "refill", "sample"],
            0,
            refilled(0, Some(true))
        )
    );
    assert_eq!(
        go(0, &[0, without, nothing, 0, without]),
        (
            vec![P, "sample", "refill", "last refill", "sample"],
            0,
            refilled(1, Some(false))
        )
    );
    // The refill fails: the pass was complete, and its code stays.
    assert_eq!(
        go(0, &[0, without, 1]),
        (vec![P, "sample", "refill"], 0, refilled(0, None))
    );
    // Beside another program that goes on nothing is tried twice, and it is said.
    let beside = Seen {
        others: 2,
        kept: Some(false),
        ..Seen::default()
    };
    assert_eq!(go(2, &[0, without]), (vec![L, "sample"], 0, beside));
    // A pass that fails, or has nothing to do, ends as it does without the check.
    for code in [1, 3, -1073741819] {
        assert_eq!(go(0, &[code]), (vec![P], code, Seen::default()));
    }
    assert_eq!(go(0, &[0, UNKNOWN]), (vec![P, "sample"], 0, seen));
}

#[test]
fn a_sample_is_about_a_hundred_of_the_whole_and_says_what_it_can() {
    let keys: Vec<String> = (0..94_128u32)
        .map(|i| blake3::hash(&i.to_le_bytes()).to_hex()[..32].to_owned())
        .collect();
    for run in [0, 7, 1_234_567] {
        let n = keys
            .iter()
            .filter(|k| in_sample(k, keys.len(), run))
            .count();
        assert!((60..=140).contains(&n), "{n}");
    }
    let of = |run| keys.iter().filter(move |k| in_sample(k, 94_128, run));
    assert!(of(1).ne(of(2)), "another one in another run");
    assert!(
        keys[..150].iter().all(|k| in_sample(k, 150, 5)),
        "all of a few"
    );
    assert_eq!(verdict(96, 96, 3), 0);
    assert_eq!(verdict(96, 96, 90), WITHOUT);
    assert_eq!(verdict(96, 20, 20), UNKNOWN);
    assert_eq!(verdict(0, 0, 0), UNKNOWN);
}

#[test]
fn it_waits_for_others_no_longer_than_it_may() {
    let mut left = 4;
    let ends = || {
        left -= 1;
        left
    };
    assert_eq!(wait_for(Duration::from_secs(20), ends), 0);
    let began = Instant::now();
    assert_eq!(wait_for(Duration::from_millis(500), || 2), 2);
    assert!((500..5000).contains(&began.elapsed().as_millis()));
}

fn again(test: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    let name = format!("pipeline::offline::check::tests::{test}");
    command.args(["--exact", &name, "--nocapture"]);
    command
}

/// Real processes: another one of our name is seen while it runs, and one that is
/// started here ends with the process that started it, however that ends.
#[test]
fn others_are_seen_and_what_is_started_here_does_not_outlive_us() {
    const PART: &str = "JAXE_TEST_CHECK_FAMILY";
    const TEST: &str = "others_are_seen_and_what_is_started_here_does_not_outlive_us";
    match std::env::var(PART).as_deref() {
        Ok("child") => {
            println!("child {}.", std::process::id());
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        Ok("parent") => {
            let _ = Family::new().unwrap().run(again(TEST).env(PART, "child"));
            return;
        }
        _ => {}
    }
    let folder = Folder::new("family");
    let log = folder.0.join("log");
    let mut parent = again(TEST)
        .env(PART, "parent")
        .stdout(fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let ours = || others_of(&own_name().unwrap(), processes(), std::process::id());
    let until = |ready: &dyn Fn() -> bool| {
        let began = Instant::now();
        while !ready() {
            assert!(began.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let child = || -> Option<u32> {
        let text = fs::read_to_string(&log).ok()?;
        text.split("child ").nth(1)?.split('.').next()?.parse().ok()
    };
    until(&|| child().is_some());
    let child = child().unwrap();
    let there = ours();
    assert!(
        there.contains(&parent.id()) && there.contains(&child),
        "{there:?}"
    );
    assert!(!there.contains(&std::process::id()));
    // As a launcher cancels it.
    parent.kill().unwrap();
    parent.wait().unwrap();
    until(&|| !ours().contains(&child));
}

/// The whole of it with real processes and a stand-in for the driver, which keeps
/// nothing of the first: that one ends early, and the second does it all.
#[test]
fn a_process_the_driver_keeps_nothing_of_ends_early_and_another_does_it() {
    const TEST: &str = "a_process_the_driver_keeps_nothing_of_ends_early_and_another_does_it";
    const FIRST: &str = "JAXE_TEST_CHECK_FIRST";
    if let Some(first) = std::env::var_os(FIRST) {
        let mut watch = Watch::begin();
        let files = Files::ours().unwrap();
        let own = files.folder.join(format!("{}.a.b.c.0.parc", files.program));
        // Which process it is: each leaves a file of its own.
        let nth =
            (0..).find(|i| fs::File::create_new(Path::new(&first).join(format!("{i}"))).is_ok());
        println!("{:?} as {}.", nth.unwrap(), role().text());
        if role() == Role::Sample {
            std::process::exit(0);
        }
        (0..ENOUGH).for_each(|_| note(false, SLOW));
        if nth != Some(0) {
            fs::write(&own, vec![1; 2 * MIB]).unwrap();
        }
        let began = Instant::now();
        while began.elapsed() < 4 * AFTER {
            Watch::look(&mut watch);
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("to its end.");
        std::process::exit(0);
    }
    let folder = Folder::new("whole");
    let processes = folder.0.join("processes");
    fs::create_dir(&processes).unwrap();
    let name = own_name().unwrap();
    folder.file(&format!("{}.a.b.c.0.parc", program(&name)), 10);
    folder.file("66eda424.a.b.c.0.parc", 77);
    let before = fs::metadata(folder.dxc().join("66eda424.a.b.c.0.parc")).unwrap();
    let files = Files::of(&folder.dxc(), &name);
    let (family, log) = (Family::new().unwrap(), folder.0.join("log"));
    let code = have_it_done(
        &files,
        || 0,
        |role| {
            let log = fs::File::options().create(true).append(true).open(&log);
            family.run(
                again(TEST)
                    .env(ROLE, role.text())
                    .env(FIRST, &processes)
                    .env("LOCALAPPDATA", &folder.0)
                    .stdout(log.unwrap()),
            )
        },
    );
    let log = fs::read_to_string(log).unwrap();
    assert_eq!(code, Some(0), "{log}");
    let said: Vec<&str> = log
        .lines()
        .filter(|line| {
            line.contains(" as ") || line.contains("precompile:") || line.contains("to its end")
        })
        .collect();
    assert_eq!(said.len(), 5, "{log}");
    assert!(
        said[0].contains("0 as pass 0 1.") && said[1].contains("keeps nothing"),
        "{log}"
    );
    assert!(
        said[2].contains("1 as pass 1") && said[2].ends_with(" 1."),
        "{log}"
    );
    assert!(
        said[3].contains("to its end") && said[4].contains("2 as sample."),
        "{log}"
    );
    assert_eq!(files.held().1, 2 * MIB as u64);
    // The other program's is as it was.
    let after = fs::metadata(folder.dxc().join("66eda424.a.b.c.0.parc")).unwrap();
    assert_eq!(
        (after.len(), after.modified().unwrap()),
        (77, before.modified().unwrap())
    );
}

/// The way of the real pass, from its first call to the end of its processes, with a
/// stand-in for the driver and for the work: what each says at its end is in the log,
/// and the one that waits holds nothing of the cache.
#[test]
fn what_is_said_at_the_end_is_in_the_log_and_the_cache_is_free_meanwhile() {
    const TEST: &str = "what_is_said_at_the_end_is_in_the_log_and_the_cache_is_free_meanwhile";
    const CACHE: &str = "JAXE_TEST_CHECK_CACHE";
    let snapshot = |shaders: &Path| shaders.join("translations-v1.pack");
    if let Some(shaders) = std::env::var_os(CACHE).map(PathBuf::from) {
        jaxe_core::logging::init();
        // (Its thread runs, as after minutes of a pass.)
        tracing::info!(role = role().text(), "a process of the pass");
        std::thread::sleep(Duration::from_millis(100));
        match role() {
            Role::Plain => {
                let done = crate::pipeline::precompile_in(shaders);
                panic!("others do it, and this one ends behind them: {done:?}");
            }
            Role::Sample => {
                (0..SAMPLE).for_each(|_| note(true, Duration::ZERO));
                say_sample(SAMPLE as u64);
            }
            _ => {
                // Said now: an error would take the lines before it along.
                let _ = crate::host::host();
                // As the one that builds it opens it (`shader_cache::packed`).
                use std::os::windows::fs::OpenOptionsExt;
                let mut options = fs::File::options();
                options.create(true).append(true).share_mode(4);
                let free = options.open(snapshot(&shaders)).is_ok();
                tracing::info!(free, "the snapshot");
                std::thread::sleep(Duration::from_millis(100));
                crate::pipeline::logged(|| tracing::info!("the last line of the pass"));
                std::process::exit(0);
            }
        }
    }
    let folder = Folder::new("way");
    let (shaders, own) = (folder.0.join("cache/shaders"), folder.0.join("own"));
    fs::create_dir_all(&shaders).unwrap();
    fs::create_dir_all(&own).unwrap();
    let log = folder.0.join("log");
    let status = again(TEST)
        .env(CACHE, &shaders)
        .env("JAXE_PRECOMPILE_CHECK", "1")
        .env("JAXE_TEST_CHECK_CARD", "1")
        .env("JAXE_SHADER_REPLACE", &own)
        .env("LOCALAPPDATA", &folder.0)
        .env("NO_COLOR", "1")
        .env_remove("JAXE_LOG")
        .stdout(std::process::Stdio::null())
        .stderr(fs::File::create(&log).unwrap())
        .status()
        .unwrap();
    let log = fs::read_to_string(log).unwrap();
    assert_eq!(status.code(), Some(0), "{log}");
    let mut missing = Vec::new();
    for line in [
        "the last line of the pass",
        "a sample created from its blobs",
        "what the driver kept of the prepared pipelines",
        "free=true",
    ] {
        if log.matches(line).count() != 1 {
            missing.push(line);
        }
    }
    assert!(missing.is_empty(), "{missing:?}: {log}");
}
