use super::*;

/// A driver's answers by question, and how many bytes each was asked for with.
fn answers(card: &[(i32, &[u32])]) -> (Answers, Vec<(i32, usize)>) {
    let mut asked = Vec::new();
    let answers = Answers::of(|feature, words| {
        asked.push((feature.0, size_of_val(words)));
        let Some((_, said)) = card.iter().find(|(f, _)| *f == feature.0) else {
            return false;
        };
        assert_eq!(said.len(), words.len(), "{feature:?}");
        words.copy_from_slice(said);
        true
    });
    (answers, asked)
}

#[test]
fn each_question_has_its_number_and_the_size_of_its_structure() {
    let (_, mut asked) = answers(&[]);
    asked.sort_unstable();
    // d3d12.h of the Agility SDK 1.621: the feature's number, and the size of
    // its D3D12_FEATURE_DATA structure, which the runtime checks.
    assert_eq!(asked, [(59, 16), (63, 4), (65, 16), (71, 12), (79, 4), (81, 8)]);
}

#[test]
fn the_line_says_every_answer_and_tells_a_no_from_none() {
    let (new, _) = answers(&[
        (59, &[0, 0, 1, 0]),
        (63, &[2]),
        (65, &[1, 1, 16_777_215, 4_194_303]),
        (71, &[1, 2, 0x41]),
        (79, &[1]),
        (81, &[1, 0]),
    ]);
    assert_eq!(
        new.text(),
        "groups in x of one dispatch: 16777215, of a mesh dispatch 4194303; rays sorted by the \
         card: yes; shader databases of our own: yes; shaders write depth: yes; copies in one \
         call: yes, by the driver; dump files: Windows yes, driver tier 2, options 0x41; fences \
         inside a list: tier 1"
    );
    let (old, _) = answers(&[(65, &[0, 1, 65_535, 65_535]), (63, &[1]), (81, &[0, 0])]);
    let line = old.text();
    for part in [
        "one dispatch: 65535, of a mesh dispatch 65535;",
        "by the card: no;",
        "our own: not answered;",
        "write depth: no;",
        "one call: one after another, by the runtime;",
        "dump files: not answered;",
        "a list: not answered",
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

#[test]
fn the_most_groups_are_the_drivers_and_never_under_what_every_device_runs() {
    let most = |said: Option<u32>| {
        let options = said.map(|groups| [0, 1, groups, groups]);
        answers(options.as_ref().map(|o| (65, &o[..])).as_slice()).0.most_groups()
    };
    assert_eq!(most(Some(16_777_215)), 16_777_215);
    assert_eq!(most(Some(65_535)), 65_535);
    // A driver that leaves the field at zero, and a runtime without it.
    assert_eq!(most(Some(0)), 65_535);
    assert_eq!(most(None), 65_535);
}

/// An object with `ID3D12DeviceStatistics`' table of methods.
#[repr(C)]
struct Counter {
    methods: *const [*const c_void; 4],
    refs: AtomicU32,
    counts: Statistics,
    knows: bool,
}

unsafe extern "system" fn query(this: *mut Counter, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: called with a live `Counter` and the caller's pointers.
    unsafe {
        if !(*this).knows || *iid != DEVICE_STATISTICS {
            out.write(std::ptr::null_mut());
            return windows::Win32::Foundation::E_NOINTERFACE;
        }
        (*this).refs.fetch_add(1, Relaxed);
        out.write(this.cast());
    }
    HRESULT(0)
}
unsafe extern "system" fn add_ref(this: *mut Counter) -> u32 {
    // SAFETY: as above.
    unsafe { (*this).refs.fetch_add(1, Relaxed) + 1 }
}
unsafe extern "system" fn release(this: *mut Counter) -> u32 {
    // SAFETY: as above.
    unsafe { (*this).refs.fetch_sub(1, Relaxed) - 1 }
}
unsafe extern "system" fn get(this: *mut Counter, out: *mut Statistics) -> HRESULT {
    // SAFETY: as above.
    unsafe { out.write((*this).counts) };
    HRESULT(0)
}

#[test]
fn the_runtimes_counts_are_read_through_its_interface_and_let_go() {
    // Nine words, as in d3d12.h.
    assert_eq!(size_of::<Statistics>(), 36);
    let methods = [query as *const c_void, add_ref as _, release as _, get as _];
    let mut counter = Counter {
        methods: &raw const methods,
        refs: AtomicU32::new(1),
        counts: Statistics {
            database: 0,
            pipelines: Created {
                created: 100_000,
                in_no_database: 100_000,
                in_no_cache: 1_500,
                unknown: 40,
            },
            state_objects: Created::default(),
        },
        knows: true,
    };
    let read = |counter: *mut Counter| {
        let raw = counter.cast::<c_void>();
        // SAFETY: a COM object by its layout; borrowed, so it is not released.
        statistics(unsafe { IUnknown::from_raw_borrowed(&raw) }.unwrap())
    };
    let counts = read(&raw mut counter);
    assert_eq!(counts, Some(counter.counts));
    assert_eq!(counter.refs.load(Relaxed), 1, "the interface was let go");
    let line = cache_line("the end", counts);
    assert!(
        line.starts_with(
            "driver cache, the end: 100000 pipelines created, 98460 found in a cache, 1500 in none, 40 the"
        ),
        "{line}"
    );
    // A runtime from before the interface: said, and nothing read.
    counter.knows = false;
    let none = read(&raw mut counter);
    assert_eq!(none, None);
    assert!(cache_line("the end", none).ends_with("the runtime keeps no counts"));
}

/// The code of the function `name` in `source`, without its comments.
fn body(source: &str, name: &str) -> String {
    let from = source.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("no fn {name}"));
    let end = source[from..].find("\n}\n").map_or(source.len(), |n| from + n);
    let code = source[from..end].lines().filter(|l| !l.trim_start().starts_with("//"));
    code.collect::<Vec<_>>().join("\n")
}

#[test]
fn the_host_device_is_asked_once_where_it_is_made() {
    let host = include_str!("../host.rs");
    let asks = host.matches("crate::cardcaps::ask(&device, vendor, device_id);").count();
    assert_eq!(asks, 1);
    // By then the card's ids are known, and nothing of the title has run.
    let (before, after) = host.split_once("crate::cardcaps::ask(").unwrap();
    assert!(before.contains("let (vendor, device_id) = desc"));
    assert!(after.contains("\"host device: D3D12 device made\""));
}

#[test]
fn the_runtimes_count_stands_beside_the_guess_and_at_the_end() {
    let blobs = include_str!("../pipeline/blobs.rs");
    // The end of a run and of an offline preparation both go through here.
    assert!(body(blobs, "drain_writer").contains("crate::cardcaps::driver_cache("));
    let judged = body(blobs, "note_driver_load");
    let said = judged.find("crate::cardcaps::driver_cache(").expect("not said");
    assert!(judged.find("DRIVER_CACHE.store(").unwrap() < said, "once, after the judgement");
}
