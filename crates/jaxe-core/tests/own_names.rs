use jaxe_core::own_names;

/// In a process of its own, whose environment is the player's.
#[test]
fn the_engine_reads_a_switch_given_as_ours() {
    const CASE: &str = "TEST_OWN_NAMES";
    if std::env::var_os(CASE).is_some() {
        assert_eq!(own_names::adopt(), ["BUNT_CACHE_DIR"]);
        let config = jaxe_core::Config::load().unwrap();
        assert_eq!(config.data_dir, std::path::Path::new("ours"));
        assert_eq!(config.cache_dir, std::path::Path::new("theirs"));
        assert!(std::env::vars().all(|(name, _)| !name.starts_with("BUNT_")));
        assert_eq!(own_names::adopt(), [""; 0], "once is enough");
        return;
    }
    let name = std::thread::current().name().unwrap().to_owned();
    let ended = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name])
        .env(CASE, "1")
        .env_remove("JAXE_DATA_DIR")
        .env("BUNT_DATA_DIR", "ours")
        .env("BUNT_CACHE_DIR", "not heard")
        .env("JAXE_CACHE_DIR", "theirs")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ended.stdout);
    assert!(
        ended.status.success() && said.contains("1 passed"),
        "{said}"
    );
}
