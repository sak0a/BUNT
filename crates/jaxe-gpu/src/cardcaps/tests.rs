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
fn the_host_device_is_asked_once_where_it_is_made() {
    let host = include_str!("../host.rs");
    let asks = host.matches("crate::cardcaps::ask(&device, vendor, device_id);").count();
    assert_eq!(asks, 1);
    // By then the card's ids are known, and nothing of the title has run.
    let (before, after) = host.split_once("crate::cardcaps::ask(").unwrap();
    assert!(before.contains("let (vendor, device_id) = desc"));
    assert!(after.contains("\"host device: D3D12 device made\""));
}
