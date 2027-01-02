use std::fs;
use std::path::PathBuf;

use bunt_names::home::{OWN, SHARED};

/// In a process of its own, as a start of the engine without a launcher.
#[test]
fn the_engine_alone_finds_the_folders_the_launchers_use() {
    const CASE: &str = "TEST_HOME_CASE";
    if std::env::var_os(CASE).is_some() {
        let config = jaxe_core::Config::load().unwrap();
        println!(
            "data {}\ncache {}",
            config.data_dir.display(),
            config.cache_dir.display()
        );
        return;
    }
    let local = std::env::temp_dir().join(format!("bunt-home-engine-{}", std::process::id()));
    let _ = fs::remove_dir_all(&local);
    fs::create_dir_all(&local).unwrap();
    let name = std::thread::current().name().unwrap().to_owned();
    let folders = |own: &[(&str, &str)]| {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", &name, "--nocapture"])
            .env(CASE, "1")
            .env("LOCALAPPDATA", &local);
        child
            .env_remove("JAXE_DATA_DIR")
            .env_remove("JAXE_CACHE_DIR")
            .envs(own.iter().copied());
        let ended = child.output().unwrap();
        assert!(ended.status.success(), "{ended:?}");
        let said = String::from_utf8(ended.stdout).unwrap();
        let of = |what: &str| {
            said.lines()
                .find_map(|line| line.split_once(what))
                .map(|(_, path)| PathBuf::from(path))
        };
        [of("data ").unwrap(), of("cache ").unwrap()]
    };
    let [old, new] = [SHARED, OWN].map(|name| local.join(name));
    assert_eq!(folders(&[]), [new.join("data"), new.join("cache")]);
    for folder in ["data", "cache"] {
        fs::create_dir_all(old.join(folder)).unwrap();
    }
    assert_eq!(folders(&[]), [old.join("data"), old.join("cache")]);
    fs::create_dir_all(new.join("data")).unwrap();
    assert_eq!(folders(&[]), [new.join("data"), old.join("cache")]);
    // What a launcher or the player says comes first.
    assert_eq!(
        folders(&[("JAXE_DATA_DIR", "own"), ("JAXE_CACHE_DIR", "mine")]),
        ["own", "mine"].map(PathBuf::from)
    );
    fs::remove_dir_all(local).unwrap();
}
