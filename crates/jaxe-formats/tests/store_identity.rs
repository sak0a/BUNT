//! The store of streamed data, gigabytes on a player's disk, is good for one decoder only and is emptied when
//! [`IDENTITY`] changes. These tests stand outside of the decoder's files, as those are hashed byte for byte.
use jaxe_formats::bcpack::IDENTITY;

/// With Windows line endings the same decoder has another identity, so a build from such a checkout would empty the
/// store of every player. `.gitattributes` keeps them out.
#[test]
fn the_decoder_is_checked_out_with_unix_line_endings() {
    for source in &IDENTITY[1..3] {
        assert!(!source.contains(&b'\r'), "check the decoder's sources out again, with LF");
    }
}

/// Any byte in these files empties the store of every player once, a comment as well. If that is meant, take the new
/// value over and say so in the notes for players.
#[test]
fn a_change_that_empties_every_store_is_made_on_purpose() {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for part in &IDENTITY[1..] {
        let part = bunt_names::was_bytes(part);
        for &byte in (part.len() as u64).to_le_bytes().iter().chain(&*part) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    assert_eq!(hash, 0x241f8f65178c5ec4, "{hash:#018x}");
}
