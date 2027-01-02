use super::*;

/// A folder of small files of the test's own, gone with it.
struct Cache(PathBuf);
impl Cache {
    fn new(test: &str) -> Cache {
        let dir = std::env::temp_dir().join(format!("bunt-pack-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // Any small file: the pack is a copy of them, and without one there is none.
        fs::create_dir_all(dir.join("blobs/ab")).unwrap();
        fs::write(dir.join("blobs/ab/cd"), "a small file").unwrap();
        Cache(dir)
    }

    fn blobs(&self) -> PathBuf {
        self.0.join("blobs")
    }

    fn file(&self) -> PathBuf {
        self.0.join("blobs.pack")
    }

    fn open(&self) -> Store {
        self.open_as(1, BUDGET)
    }

    fn open_as(&self, card: u8, budget: usize) -> Store {
        Store::open(&self.blobs(), [card; 32], budget)
    }
}
impl Drop for Cache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const BUDGET: usize = 1 << 20;

/// Names a single bit apart: damage to one can make it another's.
fn name(n: u8) -> Name {
    let mut name = [0xa5; 16];
    name[15] = n;
    name
}

/// The blob of pipeline `n`, and of the wrong one if it is another's.
fn blob(n: u8) -> Vec<u8> {
    (0..20 + n).map(|i| i ^ n).collect()
}

fn give(store: &Store, n: u8) -> Option<Vec<u8>> {
    store.get(&name(n)).map(|b| b.to_vec())
}

/// Three pipelines' blobs, written by a run that has ended.
fn three(cache: &Cache) -> Vec<u8> {
    let store = cache.open();
    for n in 1..=3 {
        assert!(store.add(&name(n), &blob(n)));
    }
    drop(store);
    fs::read(cache.file()).unwrap()
}

#[test]
fn what_one_run_adds_the_next_has_in_memory() {
    let cache = Cache::new("round");
    let store = cache.open();
    assert_eq!((store.entries(), give(&store, 1)), (0, None));
    assert!(!cache.file().exists(), "nothing is written for nothing");
    for n in 1..=3 {
        assert!(store.add(&name(n), &blob(n)));
        // At once, without the file: one let go is asked for again in the same run.
        assert_eq!(give(&store, n), Some(blob(n)));
    }
    assert!(!store.add(&name(2), &blob(2)), "it has that one");
    drop(store);
    let store = cache.open();
    // The file can be gone, or in use elsewhere: it was read once.
    fs::remove_file(cache.file()).unwrap();
    assert_eq!(store.entries(), 3);
    assert!((1..=3).all(|n| give(&store, n) == Some(blob(n)) && store.has(&name(n))));
    assert!(give(&store, 4).is_none() && !store.has(&name(4)));
}

#[test]
fn a_newer_blob_of_a_name_counts_in_this_run_and_the_next() {
    let cache = Cache::new("newer");
    three(&cache);
    let store = cache.open();
    assert!(store.add(&name(2), b"after a new driver"));
    assert_eq!(give(&store, 2).unwrap(), b"after a new driver");
    drop(store);
    assert_eq!(give(&cache.open(), 2).unwrap(), b"after a new driver");
    assert_eq!(give(&cache.open(), 3), Some(blob(3)));
}

/// Each bit of a pack flipped, and it cut at each length: a blob is the right one
/// or not there, and what comes after is written and found again.
#[test]
fn no_damage_gives_a_wrong_blob_or_stops_the_next_run() {
    let cache = Cache::new("damage");
    let whole = three(&cache);
    let mut lost = [0; 2];
    let mut look = |bytes: &[u8], what: &str| {
        fs::write(cache.file(), bytes).unwrap();
        let store = cache.open();
        let mut there = 0;
        for n in 1..=3 {
            let given = give(&store, n);
            assert!(
                given.is_none() || given == Some(blob(n)),
                "{what}: a wrong blob for {n}"
            );
            there += usize::from(given.is_some());
        }
        lost[usize::from(there == 0)] += 1;
        // The small files give what is missing, and the pack takes it again.
        for n in 1..=4 {
            store.add(&name(n), &blob(n));
            assert_eq!(give(&store, n), Some(blob(n)), "{what}");
        }
        drop(store);
        let store = cache.open();
        for n in 1..=4 {
            assert_eq!(
                give(&store, n),
                Some(blob(n)),
                "{what}: {n} at the start after"
            );
        }
    };
    look(&whole, "as it is");
    for at in 0..whole.len() {
        for bit in 0..8 {
            let mut bytes = whole.clone();
            bytes[at] ^= 1 << bit;
            look(&bytes, &format!("bit {bit} of byte {at}"));
        }
        look(&whole[..at], &format!("cut to {at}"));
        // A power cut can leave zeros where the end was to be.
        let mut bytes = whole.clone();
        bytes[at..].fill(0);
        look(&bytes, &format!("zeros from {at}"));
    }
    look(b"", "empty");
    look(
        &[&whole[..], b"BLOB\xff\xff\xff\xff"].concat(),
        "a record of 4 GB",
    );
    // All three are lost only by damage to the head or to the first record's mark
    // and length, by a cut or zeros before its end, and with no file at all.
    let first = HEAD + FRAME + blob(1).len();
    assert_eq!(lost[1], 8 * (HEAD + 8) + 2 * first + 1);
    assert_eq!(lost[0] + lost[1], 10 * whole.len() + 3);
}

#[test]
fn a_pack_of_another_card_driver_or_format_is_thrown_away_whole() {
    let cache = Cache::new("foreign");
    let whole = three(&cache);
    let store = cache.open_as(2, BUDGET);
    assert!(store.entries() == 0 && give(&store, 1).is_none());
    // Only read so far: the owner's own card may be back at the next start.
    assert_eq!(fs::read(cache.file()).unwrap(), whole);
    assert!(store.add(&name(1), b"of the other card"));
    drop(store);
    assert_eq!(
        give(&cache.open_as(2, BUDGET), 1).unwrap(),
        b"of the other card"
    );
    assert_eq!(cache.open().entries(), 0);
    for bytes in [b"VICBLOB1 something".as_slice(), &[0; 300], b"BUNTPSO2"] {
        fs::write(cache.file(), bytes).unwrap();
        assert_eq!(cache.open().entries(), 0);
    }
}

#[test]
fn it_goes_with_the_small_files() {
    let cache = Cache::new("cleared");
    three(&cache);
    // The launchers' Cache Storage recycles the folder, or leaves its shards empty.
    fs::remove_file(cache.blobs().join("ab/cd")).unwrap();
    assert_eq!(cache.open().entries(), 0);
    assert!(!cache.file().exists());
    three(&cache);
    fs::remove_dir_all(cache.blobs()).unwrap();
    assert_eq!(cache.open().entries(), 0);
    assert!(!cache.file().exists());
    // Repair Pipelines: with what a kill left of a new one.
    three(&cache);
    fs::write(cache.0.join("blobs.pack.new"), "half").unwrap();
    assert!(throw_away(&cache.blobs()).is_empty());
    assert_eq!(fs::read_dir(&cache.0).unwrap().count(), 0);
    assert!(throw_away(&cache.blobs()).is_empty());
}

#[test]
fn a_second_program_reads_and_leaves_the_writing_to_the_first() {
    let cache = Cache::new("two");
    three(&cache);
    let (first, second) = (cache.open(), cache.open());
    assert!(first.add(&name(4), &blob(4)));
    assert!(!second.add(&name(5), &blob(5)), "one writer at a time");
    assert_eq!(second.tidy(|| false).unwrap(), 0);
    assert!((1..=3).all(|n| give(&second, n) == Some(blob(n))));
    assert!(first.add(&name(6), &blob(6)));
    // The first ends. A third that read the pack before that keeps all of it.
    let third = cache.open();
    assert!(first.add(&name(7), &blob(7)));
    drop(first);
    assert!(third.add(&name(8), &blob(8)));
    drop(third);
    let store = cache.open();
    let there: Vec<_> = (1..=9)
        .filter(|&n| give(&store, n) == Some(blob(n)))
        .collect();
    assert_eq!(there, [1, 2, 3, 4, 6, 7, 8]);
}

#[test]
fn it_holds_no_more_than_it_may_and_says_so() {
    let cache = Cache::new("budget");
    // Two fit, and a byte is missing for the third.
    let memory = |n: u8| blob(n).len() + ENTRY;
    let room = HEAD + (1..=3).map(|n| FRAME + memory(n)).sum::<usize>() - 1;
    let store = cache.open_as(1, room);
    let taken: Vec<_> = (1..=4).filter(|&n| store.add(&name(n), &blob(n))).collect();
    assert_eq!(taken, [1, 2]);
    assert_eq!(store.bytes(), memory(1) + memory(2));
    assert!(store.counts.over.load(Relaxed) >= 1 && store.bytes() <= room);
    drop(store);
    // A larger one, from a time with more memory: as much as may be is read, and
    // the rest is not written over.
    fs::remove_file(cache.file()).unwrap();
    let whole = three(&cache);
    let store = cache.open_as(1, HEAD + FRAME + blob(1).len() + ENTRY + 10);
    assert_eq!(give(&store, 1), Some(blob(1)));
    assert!(give(&store, 2).is_none());
    assert!(!store.add(&name(9), &blob(9)));
    drop(store);
    assert_eq!(fs::read(cache.file()).unwrap(), whole);
    // Neither an empty blob nor a large one is for a pack.
    let store = cache.open();
    assert!(!store.add(&name(9), b"") && !store.add(&name(9), &vec![1; MOST_BLOB + 1]));
    assert!(store.add(&name(9), &vec![1; MOST_BLOB]));
}

#[test]
fn a_full_disk_ends_the_writing_and_no_more() {
    let cache = Cache::new("full");
    three(&cache);
    let store = cache.open();
    assert!(store.add(&name(4), &blob(4)));
    let before = fs::read(cache.file()).unwrap();
    {
        // The next write reaches the disk in part, and cutting it off fails too.
        let mut writer = lock(&store.writer);
        let WriterState::Open(open) = &mut *writer else {
            panic!("open")
        };
        let half = record(&name(5), &blob(5));
        open.file.write_all(&half[..half.len() / 2]).unwrap();
        open.file = File::open(cache.file()).unwrap();
    }
    assert!(!store.add(&name(6), &blob(6)));
    // A later write could succeed again, behind the torn record: no reader gets
    // past that one.
    assert!(matches!(*lock(&store.writer), WriterState::Off));
    assert!(!store.add(&name(7), &blob(7)), "off for this run");
    assert!((1..=4).all(|n| give(&store, n) == Some(blob(n))));
    drop(store);
    let store = cache.open();
    assert_eq!(store.entries(), 4);
    assert!(store.add(&name(7), &blob(7)));
    drop(store);
    let after = fs::read(cache.file()).unwrap();
    assert_eq!(after, [&before[..], &record(&name(7), &blob(7))].concat());
}

#[test]
fn a_stop_at_the_end_of_the_write_leaves_the_old_pack_in_place() {
    let cache = Cache::new("tidy-flush");
    let before = three(&cache);
    let store = cache.open();
    assert!(store.has(&name(2)));

    // The world arrives as the last blob goes to disk. Only the finished
    // file has the whole record and can be read on Windows.
    let new = cache.file().with_extension("pack.new");
    let ready = [&head(&[1; 32])[..], &record(&name(2), &blob(2))].concat();
    let stop = || fs::read(&new).is_ok_and(|bytes| bytes == ready);
    assert_eq!(store.tidy(stop).unwrap(), 0);
    assert_eq!(fs::read(cache.file()).unwrap(), before);
    assert!(!new.exists());

    // The writer can still append, and an uninterrupted retry works.
    assert!(store.add(&name(4), &blob(4)));
    assert!(store.tidy(|| false).unwrap() > 0);
    drop(store);
    let store = cache.open();
    assert_eq!(store.entries(), 2);
    assert_eq!(give(&store, 2), Some(blob(2)));
    assert_eq!(give(&store, 4), Some(blob(4)));
}

#[test]
fn tidying_keeps_what_was_asked_for_in_its_latest_form() {
    let cache = Cache::new("tidy");
    three(&cache);
    let store = cache.open();
    assert!(store.has(&name(1)) && store.has(&name(2)) && store.has(&name(3)));
    assert_eq!(store.tidy(|| false).unwrap(), 0, "nothing to leave out");
    drop(store);
    // A new translation: two of three names are of no pipeline any more.
    let store = cache.open();
    assert!(give(&store, 2).is_some());
    store.add(&name(2), b"replaced");
    let before = fs::metadata(cache.file()).unwrap().len();
    let went = store.tidy(|| false).unwrap();
    // One record, the latest: the one before it does not come along.
    let tidy = fs::read(cache.file()).unwrap();
    assert_eq!(
        tidy,
        [&head(&[1; 32])[..], &record(&name(2), b"replaced")].concat()
    );
    assert_eq!(went, before - tidy.len() as u64);
    // It goes on in the new file, in this run and the next.
    assert!(store.add(&name(5), &blob(5)));
    drop(store);
    let store = cache.open();
    assert_eq!(store.entries(), 2);
    assert_eq!(give(&store, 2).unwrap(), b"replaced");
    assert_eq!(give(&store, 5), Some(blob(5)));
    assert_eq!(
        fs::read_dir(&cache.0).unwrap().count(),
        2,
        "no other file is left"
    );
}

#[test]
fn the_small_files_it_lacks_are_copied_until_it_is_told_to_stop() {
    let cache = Cache::new("collect");
    three(&cache);
    let read = |name: &Name| (name[15] != 50).then(|| Arc::from(blob(name[15])));
    let store = cache.open();
    (1..=60)
        .filter(|n| !store.has(&name(*n)))
        .for_each(|n| store.missed(name(n)));
    assert_eq!(store.missing(), 57);
    assert_eq!(store.collect(4, read, || true), 0);
    assert_eq!(store.missing(), 57, "stopped, and nothing is forgotten");
    assert_eq!(
        store.collect(4, read, || false),
        56,
        "all but the one that cannot be read"
    );
    assert_eq!(store.missing(), 0);
    drop(store);
    let store = cache.open();
    assert!(
        (1..=60)
            .filter(|n| *n != 50)
            .all(|n| give(&store, n) == Some(blob(n)))
    );
    assert!(give(&store, 50).is_none());
}

#[test]
fn a_driver_that_takes_none_of_it_ends_its_use() {
    let cache = Cache::new("refused");
    let store = cache.open();
    (1..=40).for_each(|n| assert!(store.add(&name(n), &blob(n))));
    drop(store);
    let store = cache.open();
    store.refuse(&name(1));
    store.judge(0);
    assert!(
        give(&store, 1).is_none() && give(&store, 2).is_some(),
        "one is one"
    );
    (2..=16).for_each(|n| store.refuse(&name(n)));
    store.judge(1);
    assert!(give(&store, 20).is_some(), "the control: the host took one");
    store.judge(0);
    assert!((1..=40).all(|n| give(&store, n).is_none() && !store.has(&name(n))));
    // What is compiled now is the new driver's, and the old ones go.
    assert!(store.add(&name(3), b"new"));
    assert_eq!(give(&store, 3).unwrap(), b"new");
    assert!(store.tidy(|| false).unwrap() > 0);
    drop(store);
    let store = cache.open();
    assert_eq!(
        (store.entries(), give(&store, 3).unwrap()),
        (1, b"new".to_vec())
    );
}

#[test]
fn a_name_is_its_hex_digits() {
    let hex = "00112233445566778899aabbccddeeff";
    let name = name_of(hex).unwrap();
    assert_eq!((name[0], name[1], name[15]), (0, 0x11, 0xff));
    for bad in [
        "",
        "0011",
        &format!("{hex}0"),
        "z".repeat(32).as_str(),
        "+0112233445566778899aabbccddeeff",
    ] {
        assert!(name_of(bad).is_none(), "{bad}");
    }
}

/// What building the pack costs from the small files of an install, and reading it
/// at a start. `BUNT_LIST_BENCH_DIR` is a folder `pipelines`, or a copy. Only a
/// temporary file is written.
#[test]
#[ignore = "timing: BUNT_LIST_BENCH_DIR is a populated pipeline cache"]
fn the_pack_of_an_install_in_numbers() {
    use std::time::Instant;
    let Some(dir) = std::env::var_os("BUNT_LIST_BENCH_DIR").map(PathBuf::from) else {
        return;
    };
    let cache = Cache::new("numbers");
    let mut paths = HashMap::new();
    for shard in fs::read_dir(dir.join("blobs")).unwrap().flatten() {
        let first = shard.file_name().to_string_lossy().into_owned();
        for file in fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            if let Some(name) = name_of(&format!("{first}{}", file.file_name().to_string_lossy())) {
                paths.insert(name, file.path());
            }
        }
    }
    let read = |name: &Name| Some(Arc::from(fs::read(&paths[name]).ok()?.get(32..)?));
    for threads in [8, 1] {
        let _ = fs::remove_file(cache.file());
        let store = cache.open_as(1, 256 << 20);
        paths.keys().for_each(|name| store.missed(*name));
        let start = Instant::now();
        let taken = store.collect(threads, read, || false);
        println!(
            "{taken} of {} small files packed with {threads} threads in {:.1?}, {} MB, {} too large or no room",
            paths.len(),
            start.elapsed(),
            store.bytes() / 1_000_000,
            paths.len() - taken
        );
    }
    let start = Instant::now();
    let store = cache.open_as(1, 256 << 20);
    println!("read at a start in {:.1?}", start.elapsed());
    let start = Instant::now();
    let given = paths
        .keys()
        .filter(|name| store.get(name).is_some())
        .count();
    println!(
        "{given} blobs from memory with their checks in {:.1?}",
        start.elapsed()
    );
}

#[test]
fn a_run_that_asked_for_little_leaves_the_pack_as_it_is() {
    let cache = Cache::new("little");
    let store = cache.open();
    (1..=40).for_each(|n| assert!(store.add(&name(n), &blob(n))));
    drop(store);
    let whole = fs::read(cache.file()).unwrap();
    // The stored shaders are gone, or it ended early: 39 of 40 look like nobody's.
    let store = cache.open();
    assert!(give(&store, 1).is_some());
    assert_eq!(store.tidy(|| false).unwrap(), 0);
    drop(store);
    assert_eq!(fs::read(cache.file()).unwrap(), whole);
    // The control: a run that asked for as many others knows.
    let store = cache.open();
    (41..=70).for_each(|n| assert!(store.add(&name(n), &blob(n))));
    assert_eq!(store.tidy(|| true).unwrap(), 0, "told to stop");
    assert!(store.tidy(|| false).unwrap() > 0);
    drop(store);
    assert_eq!(cache.open().entries(), 30);
}

#[test]
fn a_new_translation_gets_the_room_of_the_old_one() {
    let cache = Cache::new("translation");
    let size = |n: u8| FRAME + blob(n).len() + ENTRY;
    let room = HEAD + (1..=20).map(size).sum::<usize>() + 200;
    let store = cache.open_as(1, room);
    (1..=20).for_each(|n| assert!(store.add(&name(n), &blob(n))));
    drop(store);
    let store = cache.open_as(1, room);
    let added = (101..=120)
        .filter(|&n| store.add(&name(n), &blob(n)))
        .count();
    assert!(added < 3, "{added}: the old ones fill it");
    assert_eq!(store.missing(), 20 - added, "and none is forgotten");
    assert!(store.tidy(|| false).unwrap() > 0);
    let next = store.again(&cache.blobs());
    assert!(!store.add(&name(99), &blob(99)), "one writer");
    let taken = next.collect(2, |name| Some(Arc::from(blob(name[15]))), || false);
    // The new ones are larger, so not all of them fit.
    assert!(added + taken > 6 && next.bytes() <= room, "{added} {taken}");
    drop((store, next));
    let store = cache.open_as(1, room);
    assert_eq!(store.entries(), added + taken);
    assert!((1..=20).all(|n| give(&store, n).is_none()) && store.bytes() <= room);
}

/// The thread that draws asks while another one has the blobs of this run: what was
/// read at the start comes all the same, and for the rest its small file is read.
#[test]
fn a_draw_does_not_wait_for_who_adds() {
    let cache = Cache::new("busy");
    three(&cache);
    let store = cache.open();
    assert!(store.add(&name(4), &blob(4)));
    std::thread::scope(|scope| {
        let (say, heard) = std::sync::mpsc::channel();
        let held = lock(&store.fresh);
        scope.spawn(|| {
            let say = say;
            for n in [1, 4] {
                say.send(give(&store, n)).unwrap();
            }
            store.refuse(&name(4));
            say.send(None).unwrap();
        });
        let long = std::time::Duration::from_secs(5);
        let given: Vec<_> = (0..3)
            .map_while(|_| heard.recv_timeout(long).ok())
            .collect();
        // (Before the check: a failed one waits for the other thread.)
        drop(held);
        assert_eq!(given, [Some(blob(1)), None, None]);
    });
    assert_eq!(give(&store, 4), Some(blob(4)), "and it is there after that");
}

#[test]
fn a_pc_with_little_memory_is_asked_for_it_by_a_number() {
    let gib = |n: u64| n << 30;
    let mb = |text: &str, ram| budget(size(text).unwrap(), ram) >> 20;
    assert_eq!([8, 16, 24, 32].map(|n| mb("1", gib(n))), [0, 0, 256, 256]);
    assert_eq!(mb("1", gib(24) - (700 << 20)), 256, "as Windows reports it");
    assert_eq!(
        [mb(" 128 ", gib(16)), mb("1024", gib(8)), mb("16", gib(64))],
        [128, 1024, 16]
    );
    for off in ["", "0", "2", "15", "1025", "-1", "on", "128MB"] {
        assert_eq!(size(off), None, "{off}");
    }
}

#[test]
fn given_back_it_holds_nothing_and_the_next_start_has_all() {
    let cache = Cache::new("gone");
    three(&cache);
    let store = cache.open();
    assert!(store.add(&name(4), &blob(4)));
    store.missed(name(5));
    let held = store.bytes();
    std::thread::scope(|scope| {
        // Beside threads that ask: the right one or none.
        for _ in 0..3 {
            scope.spawn(|| {
                for n in (1..=4).cycle().take(4000) {
                    let given = give(&store, n);
                    assert!(given.is_none() || given == Some(blob(n)));
                }
            });
        }
        assert_eq!(store.let_go(), held);
    });
    assert_eq!((store.bytes(), store.entries(), store.missing()), (0, 0, 0));
    assert!(store.is_gone() && (1..=4).all(|n| give(&store, n).is_none() && !store.has(&name(n))));
    assert!(!store.add(&name(6), &blob(6)) && store.bytes() == 0);
    assert_eq!(store.tidy(|| false).unwrap(), 0);
    let next = cache.open();
    assert!((1..=4).all(|n| give(&next, n) == Some(blob(n))));
    // The file was let go of as well.
    assert!(next.add(&name(6), &blob(6)));
}

/// A later blob of a name is asked for first, and the one read at the start is not.
#[test]
fn a_replaced_blob_does_not_come_back_while_another_thread_adds() {
    let cache = Cache::new("replaced");
    three(&cache);
    let store = cache.open();
    assert!(store.add(&name(2), b"newer"));
    let held = lock(&store.fresh);
    assert_eq!(give(&store, 2), None, "its small file is the newer one too");
    drop(held);
    assert_eq!(give(&store, 2).unwrap(), b"newer");
}

#[cfg(windows)]
#[test]
fn the_priority_is_asked_for_at_a_place_of_eight_bytes() {
    assert_eq!(align_of::<Hint>(), 8);
    // Said and not assumed: another file system can have none.
    let cache = Cache::new("priority");
    three(&cache);
    println!("{:?}", low_priority(&File::open(cache.file()).unwrap()));
}

#[test]
fn a_collection_in_progress_cannot_put_names_back_after_release() {
    let cache = Cache::new("collect-release");
    three(&cache);
    let store = cache.open();
    for n in 4..=64 {
        store.missed(name(n));
    }
    // A normal interruption leaves the work for the next collection.
    assert_eq!(store.collect(1, |_| unreachable!(), || true), 0);
    assert_eq!(store.missing(), 61);
    let before = fs::read(cache.file()).unwrap();
    // The heap worker releases the pack while a small file is being read.
    let taken = store.collect(
        1,
        |n| {
            assert!(!store.is_gone());
            store.let_go();
            Some(Arc::from(blob(n[15])))
        },
        || false,
    );
    assert_eq!(taken, 0);
    assert_eq!(store.missing(), 0, "including the unvisited names");
    // A file check may also finish late.
    store.missed(name(65));
    assert_eq!(store.missing(), 0);
    assert_eq!(fs::read(cache.file()).unwrap(), before);
    assert_eq!(give(&cache.open(), 1), Some(blob(1)));
}
