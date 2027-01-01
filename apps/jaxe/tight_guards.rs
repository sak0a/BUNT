//! Checks of the build script (`build.rs`), here so that `crates/jaxe-shader/tests/replacement_lanes.rs` can test them.

/// The plain form of a tight ray program and its variants with the guards against hangs have to be different
/// programs, as today's are. Two equal ones mean that a guard is there by name alone. `files`: name and contents.
pub fn all_different(files: &[(String, Vec<u8>)]) -> Result<(), String> {
    for (i, (name, bytes)) in files.iter().enumerate() {
        if let Some((other, _)) = files[..i].iter().find(|(_, b)| b == bytes) {
            return Err(format!("{name} is the same program as {other}: a guard of the base does nothing"));
        }
    }
    Ok(())
}

/// The line by which a tight text names the text it was compared with: `name` below `shaders/replace`, and the hash of
/// `base`. Of the text and not of the compiled file: that is another one with every version of DXC, and the text is what
/// the comparison was about. Git may write other line ends on Windows, so they do not count.
pub fn base_line(name: &str, base: &str) -> String {
    format!("// Base: {name}, BLAKE3 {}", blake3::hash(base.replace("\r\n", "\n").as_bytes()).to_hex())
}

/// Whether the tight text `text` was compared with `base` as it is now.
pub fn names_base(text: &str, name: &str, base: &str) -> Result<(), String> {
    let wanted = base_line(name, base);
    match text.lines().find(|line| line.starts_with("// Base: ")) {
        Some(line) if line == wanted => Ok(()),
        Some(line) if line.starts_with(&format!("// Base: {name}, ")) => Err(format!(
            "{name} is not the text this one was compared with. Bring its change over, compare both again \
             (tools/tight), then write here: {wanted}"
        )),
        Some(line) => Err(format!("it stands for {name} and says: {line}")),
        None => Err(format!("it does not say what it was compared with. After the comparison (tools/tight) write: {wanted}")),
    }
}
