//! A check of the build script (`build.rs`), here so that `crates/jaxe-shader/tests/replacement_lanes.rs` can test it.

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
