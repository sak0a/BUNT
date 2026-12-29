//! What a program says about its version.

use regex::bytes::Regex;

/// A text of a program's version resource, such as `FileVersion`. Read from the file, not through Windows, so that it is
/// the same everywhere.
pub fn version_text(program: &[u8], name: &str) -> Option<String> {
    // A String structure: its length, the length and the type of its value, its name with a zero, two bytes where the
    // next multiple of four needs them, and the value with a zero. All text is UTF-16.
    let padding = if name.len() % 2 == 1 { "\0" } else { "" };
    let name: String = format!("{name}\0{padding}")
        .chars()
        .map(|c| format!(r"\x{:02x}\x00", c as u32))
        .collect();
    let entry = Regex::new(&format!(
        r"(?s-u)..(..)\x01\x00{name}((?:[^\x00]\x00)*)\x00\x00"
    ))
    .expect("a name of letters");
    entry.captures_iter(program).find_map(|found| {
        let (length, value) = (&found[1], &found[2]);
        let length = usize::from(u16::from_le_bytes([length[0], length[1]]));
        let is_entry = length == value.len() / 2 + 1;
        is_entry.then(|| value.iter().step_by(2).map(|b| char::from(*b)).collect())
    })
}
