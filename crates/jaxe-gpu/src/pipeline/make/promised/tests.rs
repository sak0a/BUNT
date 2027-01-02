use super::*;
use crate::host::test_card::apart_with;
use crate::pipeline;
use crate::shortcuts::tests::said;

/// Windows can promise `left` GiB more, of 24.
fn leave_gib(left: f64) {
    let limit = 24u64 << 30;
    let used = limit - (left * f64::from(1 << 30)) as u64;
    *IN_PLACE.lock().unwrap() = Some((used, limit));
}

/// A pipeline of the title's with its blob on disk, as a worker finds it at the start.
struct Found(Arc<Pending>, String);

impl Found {
    fn new(name: &str) -> Self {
        let shader = pipeline::shader("pixel", name.as_bytes());
        let p = Arc::new(Pending::new(vec![shader], None));
        let key = p.key().to_owned();
        Self(p, key)
    }

    fn store(&self, dir: &std::path::Path) {
        const BLOB: &[u8] = b"made by an earlier run";
        let file = dir.join("blobs").join(&self.1[..2]).join(&self.1[2..]);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let blob = [&pipeline::blobs::header(BLOB)[..], BLOB].concat();
        std::fs::write(file, blob).unwrap();
    }

    fn start(&self) {
        self.0.queue_state.store(MAKING, Ordering::Relaxed);
        self.0.make_by(
            Some(&self.0),
            || None,
            |_| {
                let no_device = windows::Win32::Foundation::E_NOTIMPL;
                let _ = pipeline::blobs::pipeline(&self.1, "graphics", |_| Err(no_device.into()));
                None
            },
        );
    }

    /// Whether it is there for its first draw. (Without a device the answer that it cannot be
    /// made is what is kept.)
    fn is_kept(&self) -> bool {
        self.0.made.get().is_some()
    }
}

fn soon(done: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while !done() {
        if began.elapsed() > Duration::from_secs(20) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// By the real way in: a start with little to promise, the once a second of play, and the
/// workers.
#[test]
fn what_found_no_memory_at_the_start_is_kept_once_windows_has_some() {
    if apart_with(&[
        ("JAXE_PRELOAD_THREADS", "2"),
        ("JAXE_PRELOAD", "1"),
        // (Else a driver with an empty store is given each of them, kept or not.)
        ("JAXE_PRELOAD_COLD", "off"),
    ]) {
        return;
    }
    let dir = std::env::temp_dir().join(format!("jaxe-promised-{}", std::process::id()));
    let [before, first, second, never] =
        ["before", "first", "second", "never drawn"].map(Found::new);
    for p in [&before, &first, &second, &never] {
        p.store(&dir);
    }
    let drawn = [&before, &first, &second].map(|p| &p.1[..]).join("\n") + "\n";
    std::fs::write(dir.join("drawn-pipelines.txt"), drawn).unwrap();
    pipeline::use_pipeline_cache(dir.clone());

    leave_gib(4.0);
    before.start();
    assert!(before.is_kept(), "the control: an earlier run drew it");
    leave_gib(3.9);
    look();
    for p in [&first, &second, &never] {
        p.start();
        assert!(!p.is_kept());
    }
    assert_eq!(
        left().len(),
        2,
        "those that were to be kept, and not the third"
    );
    // Not at once when it is a little more again.
    leave_gib(5.9);
    idle_tick();
    assert!(is_low() && left().len() == 2);
    leave_gib(6.0);
    idle_tick();
    assert!(!is_low() && left().is_empty());
    assert!(
        soon(|| first.is_kept() && second.is_kept()),
        "left out for the rest of the run"
    );
    assert!(soon(extra::idle));
    assert!(!never.is_kept(), "the control: nobody drew it");
    // Less again: those that are there stay, and the next ones wait once more.
    let third = Found::new("third");
    third.store(&dir);
    third.0.preload_resident.store(true, Ordering::Relaxed);
    leave_gib(3.0);
    look();
    third.start();
    assert!(first.is_kept() && !third.is_kept() && left().len() == 1);
    leave_gib(9.0);
    idle_tick();
    assert!(soon(|| third.is_kept()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_line_says_each_change_and_none_says_that_nothing_changed() {
    if apart_with(&[]) {
        return;
    }
    // Between the marks nothing changes, whichever way it goes.
    let steps = [
        (4.0, ""),
        (3.9, "fell below 4 GiB"),
        (3.0, ""),
        (5.9, ""),
        (6.0, "6 GiB to give again"),
        (4.1, ""),
        (3.9, "fell below 4 GiB"),
        (20.0, "6 GiB to give again"),
    ];
    for (left, expected) in steps {
        leave_gib(left);
        let lines = said(look);
        assert_eq!(
            lines.len(),
            usize::from(!expected.is_empty()),
            "{left}: {lines:?}"
        );
        assert!(
            lines.iter().all(|line| line.contains(expected)),
            "{left}: {lines:?}"
        );
    }
}
