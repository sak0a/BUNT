use super::*;

/// A folder of the test's own, gone with it.
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("jaxe-handover-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("pipelines")).unwrap();
        Dir(dir)
    }

    fn at(&self, file: &str) -> PathBuf {
        self.0.join("pipelines").join(file)
    }

    fn lines(&self, file: &str) -> Vec<String> {
        usage::read(&self.at(file))
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// What the title created there: a compute program for each name. Their keys.
    fn create(&self, names: &[&str]) -> Vec<String> {
        let shaders: Vec<_> = names
            .iter()
            .map(|name| {
                let mut bytes = [&b"DXBC"[..], &[0; 28], name.as_bytes()].concat();
                let len = bytes.len() as u32;
                bytes[24..28].copy_from_slice(&len.to_le_bytes());
                super::super::super::shader("compute", &bytes)
            })
            .collect();
        let bodies: Vec<_> = shaders
            .iter()
            .map(|shader| {
                let mut record = Record::new(false);
                record.shader(shader);
                (String::new(), record.body())
            })
            .collect();
        let containers: Vec<_> = shaders
            .iter()
            .map(|s| (String::new(), s.container.clone()))
            .collect();
        append(&self.at(SHADERS_FILE), 0, SHADERS_TAG, &containers).unwrap();
        append(&self.at(FILE), 0, TAG, &bodies).unwrap();
        parse(&fs::read(self.at(FILE)).unwrap())
            .0
            .iter()
            .map(Listed::key)
            .collect()
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn quad(key: &str) -> String {
    super::super::super::make::quad_key(key)
}

#[test]
fn a_new_folder_gets_the_history_and_nothing_of_a_card_or_a_build() {
    let (old, new) = (Dir::new("old"), Dir::new("new"));
    let keys = old.create(&["a", "b", "c"]);
    let foreign = "f".repeat(32);
    let [a, b, _] = &keys[..] else { unreachable!() };
    let write =
        |file: &str, lines: &[&str]| fs::write(old.at(file), lines.join("\n") + "\n").unwrap();
    write(QUADS_FILE, &[a]);
    write(USED_FILE, &[b, a, &foreign, &quad(a)]);
    write(DRAWN_FILE, &[a, &quad(a), &quad(&foreign)]);
    write(HOT_FILE, &[&quad(a), a]);
    write(super::super::super::opening::SLOW_FILE, &["", b]);
    super::super::super::opening::write(
        &old.at("opening-compute-v1"),
        vec![b.clone(), foreign.clone()],
    )
    .unwrap();
    for name in [
        "blobs/ab",
        "graphics-waits-v1.txt",
        "warm-order-v1.txt",
        "driver-fill-v1.txt",
    ] {
        let path = old.at(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "of this card").unwrap();
    }
    let before = fs::read(old.at(FILE)).unwrap();

    let taken = take_lists(&old.0, &new.0).unwrap();
    let expected = Taken {
        created: 3,
        quads: 1,
        used: 3,
        drawn: 2,
        hot: 2,
        opening: 1,
        slow: 1,
        unknown: 2,
    };
    assert_eq!(taken, expected);
    assert_eq!(fs::read(new.at(FILE)).unwrap(), before);
    assert_eq!(
        fs::read(new.at(SHADERS_FILE)).unwrap(),
        fs::read(old.at(SHADERS_FILE)).unwrap()
    );
    // In the order they were first drawn, which is the order they are made in.
    assert_eq!(new.lines(HOT_FILE), [quad(a), a.clone()]);
    assert_eq!(new.lines(USED_FILE), [b.clone(), a.clone(), quad(a)]);
    assert_eq!(new.lines(QUADS_FILE), [a.clone()]);
    let mut there: Vec<_> = fs::read_dir(new.0.join("pipelines"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    there.sort();
    assert_eq!(
        there,
        [
            FILE,
            SHADERS_FILE,
            DRAWN_FILE,
            HOT_FILE,
            "opening-compute-v1",
            QUADS_FILE,
            super::super::super::opening::SLOW_FILE,
            USED_FILE,
        ]
    );
    // A second time there is nothing to add, and the source is as it was.
    let again = take_lists(&old.0, &new.0).unwrap();
    assert_eq!(
        again,
        Taken {
            unknown: 2,
            ..Taken::default()
        }
    );
    assert_eq!(new.lines(HOT_FILE).len(), 2);
    assert_eq!(fs::read(old.at(FILE)).unwrap(), before);
}

#[test]
fn a_folder_with_a_list_keeps_it_and_only_its_own_creations_count() {
    let (old, new) = (Dir::new("mixed-old"), Dir::new("mixed-new"));
    let theirs = old.create(&["shared", "another title"]);
    let own = new.create(&["shared", "own"]);
    assert_eq!(
        theirs[0], own[0],
        "the title's bytes give the key, not the folder"
    );
    fs::write(old.at(DRAWN_FILE), theirs.join("\n") + "\n").unwrap();
    fs::write(new.at(DRAWN_FILE), format!("{}\n", own[1])).unwrap();
    let before = [FILE, SHADERS_FILE].map(|f| fs::read(new.at(f)).unwrap());
    let taken = take_lists(&old.0, &new.0).unwrap();
    assert_eq!(
        taken,
        Taken {
            drawn: 1,
            unknown: 1,
            ..Taken::default()
        }
    );
    assert_eq!(new.lines(DRAWN_FILE), [own[1].clone(), own[0].clone()]);
    assert_eq!(
        [FILE, SHADERS_FILE].map(|f| fs::read(new.at(f)).unwrap()),
        before
    );
}

#[test]
fn torn_and_broken_lines_are_left_and_damaged_shaders_are_refused() {
    let (old, new) = (Dir::new("torn-old"), Dir::new("torn-new"));
    let keys = old.create(&["a", "b"]);
    // Killed while it wrote, and a line that is no text.
    let whole = [FILE, SHADERS_FILE].map(|f| fs::read(old.at(f)).unwrap());
    for (file, bytes) in [FILE, SHADERS_FILE].iter().zip(&whole) {
        fs::write(old.at(file), [&bytes[..], &[40, 0, 0, 0, 1, 2]].concat()).unwrap();
    }
    let lines = [
        b"bad\xff\n",
        keys[1].as_bytes(),
        b"\r\n",
        &keys[0].as_bytes()[..20],
    ]
    .concat();
    fs::write(old.at(DRAWN_FILE), lines).unwrap();
    let taken = take_lists(&old.0, &new.0).unwrap();
    assert_eq!((taken.created, taken.drawn, taken.unknown), (2, 1, 0));
    assert_eq!(
        [FILE, SHADERS_FILE].map(|f| fs::read(new.at(f)).unwrap()),
        whole
    );
    assert_eq!(new.lines(DRAWN_FILE), [keys[1].clone()]);

    // A container that is none: nothing is written at all.
    let (bad, empty) = (Dir::new("bad"), Dir::new("empty"));
    bad.create(&["a"]);
    let mut bytes = fs::read(bad.at(SHADERS_FILE)).unwrap();
    bytes[12] ^= 1;
    fs::write(bad.at(SHADERS_FILE), bytes).unwrap();
    let error = take_lists(&bad.0, &empty.0).unwrap_err().to_string();
    assert!(error.contains("damaged"), "{error}");
    assert_eq!(fs::read_dir(empty.0.join("pipelines")).unwrap().count(), 0);
}

#[test]
fn a_folder_that_has_nothing_to_give_is_refused_and_changes_nothing() {
    let (old, new) = (Dir::new("none-old"), Dir::new("none-new"));
    // Lists of keys alone, with no creations to know them by.
    fs::write(old.at(DRAWN_FILE), format!("{}\n", "a".repeat(32))).unwrap();
    assert!(take_lists(&old.0, &new.0).is_err());
    assert_eq!(fs::read_dir(new.0.join("pipelines")).unwrap().count(), 0);
    old.create(&["a"]);
    assert!(
        take_lists(&old.0, &old.0.join("pipelines")).is_err(),
        "itself"
    );
    assert!(take_lists(&old.0.join("missing"), &new.0).is_err());
    // A list whose shaders are gone is a list, and stays as it is.
    let own = new.create(&["own"]);
    fs::remove_file(new.at(SHADERS_FILE)).unwrap();
    let before = fs::read(new.at(FILE)).unwrap();
    assert_eq!(take_lists(&old.0, &new.0).unwrap().created, 0);
    assert_eq!(fs::read(new.at(FILE)).unwrap(), before);
    assert!(!new.at(SHADERS_FILE).exists() && own.len() == 1);
}

/// A folder with a history in each of the lists.
fn full(name: &str) -> (Dir, Vec<String>) {
    let old = Dir::new(name);
    let keys = old.create(&["a", "b", "c"]);
    for file in [QUADS_FILE, USED_FILE, DRAWN_FILE, HOT_FILE] {
        fs::write(old.at(file), keys.join("\n") + "\n").unwrap();
    }
    fs::write(
        old.at(super::super::super::opening::SLOW_FILE),
        format!("{}\n", keys[2]),
    )
    .unwrap();
    let opening = old.at("opening-compute-v1");
    super::super::super::opening::write(&opening, keys.clone()).unwrap();
    (old, keys)
}

#[test]
fn a_copy_ended_between_the_shaders_and_the_list_is_done_again() {
    let (old, keys) = full("half-old");
    let shaders = fs::read(old.at(SHADERS_FILE)).unwrap();
    // What it leaves: the shaders with no list, and what it was writing.
    let new = Dir::new("half-new");
    fs::write(new.at(SHADERS_FILE), &shaders).unwrap();
    fs::write(new.at("created-pipelines.4711.tmp"), "half").unwrap();
    let taken = take_lists(&old.0, &new.0).unwrap();
    assert_eq!((taken.created, taken.drawn, taken.hot), (3, 3, 3));
    assert_eq!(new.lines(DRAWN_FILE), keys);
    assert!(!new.at("created-pipelines.4711.tmp").exists());
    // The title's own save, ended there as well: its shaders are of no list, and
    // the title gives them again.
    let own = Dir::new("half-own");
    own.create(&["of its own"]);
    fs::remove_file(own.at(FILE)).unwrap();
    assert_eq!(take_lists(&old.0, &own.0).unwrap().created, 3);
    assert_eq!(fs::read(own.at(SHADERS_FILE)).unwrap(), shaders);
}

/// What the cache of a session says without playing again: whether the lists were
/// filled, which pipelines its longest waits were for, and what reading a blob
/// costs on that disk. `JAXE_LIST_BENCH_DIR` is its folder `pipelines`, which is
/// only read. The first reads are of files nothing has opened since the start of
/// Windows, if it was started since.
#[test]
#[ignore = "read-only: JAXE_LIST_BENCH_DIR is a populated pipeline cache"]
fn the_lists_waits_and_blobs_of_an_install() {
    use std::time::Instant;
    let Some(dir) = std::env::var_os("JAXE_LIST_BENCH_DIR").map(PathBuf::from) else {
        return;
    };
    let list = parse(&fs::read(dir.join(FILE)).unwrap()).0;
    let created: HashSet<String> = list.iter().map(Listed::key).collect();
    let compute: HashSet<String> = list
        .iter()
        .filter(|l| matches!(l.shaders.as_slice(), [("compute", _)]))
        .map(Listed::key)
        .collect();
    let quads: HashSet<String> = created.iter().map(|key| quad(key)).collect();
    let kind = |key: &str| {
        if compute.contains(key) {
            0
        } else if created.contains(key) {
            1
        } else if quads.contains(key) {
            2
        } else {
            3
        }
    };
    println!(
        "{} created, {} of them compute",
        created.len(),
        compute.len()
    );
    for file in [
        QUADS_FILE,
        USED_FILE,
        DRAWN_FILE,
        HOT_FILE,
        super::super::super::opening::SLOW_FILE,
    ] {
        let mut by_kind = [0; 4];
        let text = usage::read(&dir.join(file));
        let keys: HashSet<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        keys.iter().for_each(|key| by_kind[kind(key)] += 1);
        println!(
            "{file}: {} keys, compute, graphics, quad masks, not known {by_kind:?}",
            keys.len()
        );
    }
    let mut waits = [(0, 0u64, 0u64); 4];
    for line in fs::read_to_string(dir.join("graphics-waits-v1.txt"))
        .unwrap_or_default()
        .lines()
    {
        if let Some((key, us)) = line.split_once(' ')
            && let Ok(us) = us.parse::<u64>()
        {
            let wait = &mut waits[kind(key)];
            *wait = (wait.0 + 1, wait.1 + us / 1000, wait.2.max(us / 1000));
        }
    }
    println!(
        "longest graphics waits (number, ms together, ms longest) by the same kinds {waits:?}"
    );
    let mut blobs: Vec<_> = fs::read_dir(dir.join("blobs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|shard| fs::read_dir(shard.path()).ok())
        .flat_map(|shard| shard.flatten().map(|file| file.path()))
        .collect();
    blobs.sort();
    let sample: Vec<_> = blobs.iter().step_by((blobs.len() / 2000).max(1)).collect();
    let mut bytes = 0;
    for round in ["first", "again"] {
        let mut us: Vec<_> = sample
            .iter()
            .map(|path| {
                let start = Instant::now();
                bytes += fs::read(path).map_or(0, |b| b.len());
                start.elapsed().as_micros()
            })
            .collect();
        us.sort_unstable();
        if let [.., longest] = us[..] {
            println!(
                "{} of {} blobs read {round}: median {} us, p95 {} us, longest {longest} us, {} bytes each",
                us.len(),
                blobs.len(),
                us[us.len() / 2],
                us[us.len() * 95 / 100],
                bytes / us.len() / if round == "first" { 1 } else { 2 }
            );
        }
    }
}

/// Ended before any of its writes, a folder either still looks new to the launchers
/// and gets everything from the next copy, or has everything already.
#[test]
fn a_copy_ended_anywhere_is_done_again_as_a_whole() {
    let (old, _) = full("ended-old");
    let content = |dir: &Dir| {
        let (mut files, mut dirs) = (Vec::new(), vec![dir.0.join("pipelines")]);
        while let Some(at) = dirs.pop() {
            for entry in fs::read_dir(at).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let name = path.strip_prefix(&dir.0).unwrap().to_owned();
                    files.push((name, fs::read(&path).unwrap()));
                }
            }
        }
        files.sort();
        files
    };
    let whole = Dir::new("ended-whole");
    take_lists(&old.0, &whole.0).unwrap();
    let whole = content(&whole);
    assert_eq!(whole.len(), 8);
    let mut ended = 0;
    loop {
        let new = Dir::new("ended-new");
        WRITES.set(ended);
        let first = take_lists(&old.0, &new.0);
        WRITES.set(usize::MAX);
        if first.is_ok() {
            break;
        }
        // The launchers ask again only while this is not there.
        assert!(!new.at(DRAWN_FILE).exists(), "ended before write {ended}");
        take_lists(&old.0, &new.0).unwrap();
        assert!(content(&new) == whole, "ended before write {ended}");
        ended += 1;
    }
    assert_eq!(ended, 8, "each file is a write of its own");
}
