//! BUNT is made from Jaxe, and everything had that name until `tools/to_bunt.py` gave it ours. What was written before
//! still has the old one: the files of a player, the switches in an environment, and above all the cache. **This is the
//! only place that knows the old names.** Whoever has to read something old asks here.
//!
//! A cache takes minutes to hours to make again, and the keys in it are hashes of names and of whole source files. So
//! the keys and the heads of those files go on with the old spelling, which [`old!`] and [`was`] make from ours, letter
//! by letter. Nobody sees them, an older version can use the same cache, and nothing has to be moved or made twice.

pub mod home;
pub mod switches;

use std::borrow::Cow;

const PAIRS: [([u8; 4], [u8; 4]); 3] = [
    (*b"bunt", *b"jaxe"),
    (*b"BUNT", *b"JAXE"),
    (*b"Bunt", *b"Jaxe"),
];

/// The old spelling of some bytes, for a constant: [`old!`].
pub const fn spelling<const N: usize>(mut text: [u8; N]) -> [u8; N] {
    let mut at = 0;
    while at + 4 <= N {
        let mut pair = 0;
        while pair < PAIRS.len() {
            let (new, old) = (PAIRS[pair].0, PAIRS[pair].1);
            if text[at] == new[0]
                && text[at + 1] == new[1]
                && text[at + 2] == new[2]
                && text[at + 3] == new[3]
            {
                text[at] = old[0];
                text[at + 1] = old[1];
                text[at + 2] = old[2];
                text[at + 3] = old[3];
                at += 3;
                break;
            }
            pair += 1;
        }
        at += 1;
    }
    text
}

/// What these bytes were before, as a constant: the head of a file, say, that older versions wrote and can still read.
#[macro_export]
macro_rules! old {
    ($text:literal) => {{
        const OLD: [u8; $text.len()] = $crate::spelling(*$text);
        &OLD
    }};
}

/// The same for a text.
#[macro_export]
macro_rules! old_text {
    ($text:literal) => {{
        const OLD: &str = match ::core::str::from_utf8($crate::old!($text)) {
            Ok(text) => text,
            Err(_) => panic!("no text"),
        };
        OLD
    }};
}

/// Where a file that a key is made from had to change because of the names: what is there now, and what was. Only for
/// [`was`]: it says the key is still the one of the text before.
const CHANGED: [(&str, &str); 7] = [
    // jaxe-shader, which had its own name in every program it wrote, and has to go on with it: `MARK`.
    ("self.m.md_str(bunt_names::MARK)", "self.m.md_str(\"bunt\")"),
    (
        "pub const BARY_NAME: &str = bunt_names::BARY;",
        "pub const BARY_NAME: &str = \"BUNTBARY\";",
    ),
    (
        "pub const VERTEX_PREFIX: &str = bunt_names::VERTEX;",
        "pub const VERTEX_PREFIX: &str = \"BUNTV\";",
    ),
    // and what hashes those files.
    (
        "struct Feed(crate::key_sources::Hasher);",
        "struct Feed(blake3::Hasher);",
    ),
    (
        "Feed(crate::key_sources::Hasher::new())",
        "Feed(blake3::Hasher::new())",
    ),
    (
        "&bunt_names::was_bytes(include_bytes!(\"dxc.rs\"))",
        "include_bytes!(\"dxc.rs\")",
    ),
    (
        "bunt_names::was_bytes(include_bytes!(\"dxc.rs\"))",
        "include_bytes!(\"dxc.rs\")",
    ),
];

/// Stands in every translated program as who made it. With another word every program would be another one for the
/// driver, and every pipeline be made again.
pub const MARK: &str = old_text!(b"bunt");
/// Names between two programs of one pipeline (`emit/bary.rs`), one of which can come from the cache.
pub const BARY: &str = old_text!(b"BUNTBARY");
pub const VERTEX: &str = old_text!(b"BUNTV");

/// A text that a key is made from, as it was under the old names.
pub fn was(text: &str) -> Cow<'_, str> {
    let named = PAIRS
        .iter()
        .any(|(new, _)| text.contains(std::str::from_utf8(new).expect("letters")));
    if !named && !CHANGED.iter().any(|(now, _)| text.contains(now)) {
        return Cow::Borrowed(text);
    }
    let mut text = text.to_owned();
    for (now, before) in CHANGED {
        if text.contains(now) {
            text = text.replace(now, before);
        }
    }
    let mut bytes = text.into_bytes();
    let mut at = 0;
    while at + 4 <= bytes.len() {
        match PAIRS.iter().find(|(new, _)| *new == bytes[at..at + 4]) {
            Some((_, old)) => {
                bytes[at..at + 4].copy_from_slice(old);
                at += 4;
            }
            None => at += 1,
        }
    }
    Cow::Owned(String::from_utf8(bytes).expect("only letters were exchanged"))
}

/// [`was`] for the bytes of a file. One that is no text has no names.
pub fn was_bytes(file: &[u8]) -> Cow<'_, [u8]> {
    match std::str::from_utf8(file).map(was) {
        Ok(Cow::Owned(text)) => Cow::Owned(text.into_bytes()),
        _ => Cow::Borrowed(file),
    }
}

/// Whether a file of the cache is the copy of the game's program that an earlier version made, `jaxe-image-<hash>.dll`.
pub fn is_former_image(name: &str) -> bool {
    let hash = name
        .strip_prefix(old_text!(b"bunt-image-"))
        .and_then(|rest| rest.strip_suffix(".dll"));
    hash.is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The exact keys that the engine and the launcher note behind a line of `bindings.ini`, as the comment after the `#`:
/// under today's word, which they write, or under the former one. Empty for any other comment.
pub fn exact_keys(comment: &str) -> &str {
    let found = ["bunt-scan ", old_text!(b"bunt-scan ")]
        .iter()
        .find_map(|word| comment.strip_prefix(word));
    found.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constant_and_a_text_get_the_same_old_spelling() {
        assert_eq!(old!(b"BUNTPK01"), b"JAXEPK01");
        assert_eq!(old!(b"bunt dstorage\0\0\0"), b"jaxe dstorage\0\0\0");
        assert_eq!(old!(b"BuntShaders2\n"), b"JaxeShaders2\n");
        assert_eq!(old!(b"bun"), b"bun");
        assert_eq!(
            was("BUNT_X=1, Bunt and bunt_gpu, bunBUNT_"),
            "JAXE_X=1, Jaxe and jaxe_gpu, bunJAXE_"
        );
        assert_eq!((MARK, BARY, VERTEX), ("jaxe", "JAXEBARY", "JAXEV"));
    }

    #[test]
    fn what_has_no_name_in_it_is_not_even_copied() {
        assert!(matches!(
            was("nothing here, not even BuNT or a bunch"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(was_bytes(b"\xff\0bunt"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_former_copy_of_the_game_is_told_by_its_whole_name() {
        assert!(is_former_image("jaxe-image-0123456789abcdef.dll"));
        for name in [
            "bunt-image-0123456789abcdef.dll",
            "jaxe-image-0123.dll",
            "jaxe-image-0123456789abcdef.tmp",
            "jaxe-image-0123456789abcdeg.dll",
            "my-jaxe-image-0123456789abcdef.dll",
        ] {
            assert!(!is_former_image(name), "{name}");
        }
    }

    #[test]
    fn the_exact_keys_of_a_binding_are_read_under_both_words() {
        for comment in ["bunt-scan M:32 -", "jaxe-scan M:32 -"] {
            assert_eq!(exact_keys(comment), "M:32 -");
        }
        for comment in [
            "bunt-scan",
            "bunt-scanM:32",
            "Bunt-scan M:32",
            "my own note",
            "",
        ] {
            assert_eq!(exact_keys(comment), "", "{comment:?}");
        }
    }

    /// Every line that had to change gives back the one that stood there.
    #[test]
    fn a_changed_line_gives_back_the_old_one() {
        for (now, before) in CHANGED {
            assert_eq!(
                was(&format!("fn {now}\nBUNT_X")),
                format!("fn {}\nJAXE_X", was(before)),
                "{now}"
            );
            // Also in a file without any name of ours.
            assert_eq!(was(now), was(before));
        }
        assert_eq!(
            was("self.m.md_str(bunt_names::MARK)"),
            "self.m.md_str(\"jaxe\")"
        );
    }
}
