use super::*;

/// A stream written bit by bit, as [`Bits`] reads it.
#[derive(Default)]
struct Stream(Vec<bool>);

impl Stream {
    fn put(&mut self, n: usize, value: u32) -> &mut Self {
        self.0.extend((0..n).map(|k| value >> k & 1 != 0));
        self
    }
    fn vbr(&mut self, n: usize, mut value: u32) -> &mut Self {
        let more = 1 << (n - 1);
        while value >= more {
            self.put(n, value & (more - 1) | more);
            value >>= n - 1;
        }
        self.put(n, value)
    }
    fn align(&mut self) -> &mut Self {
        while !self.0.len().is_multiple_of(32) {
            self.0.push(false);
        }
        self
    }
    fn record(&mut self, id_bits: usize, code: u32, numbers: &[u32]) -> &mut Self {
        self.put(id_bits, UNABBREVIATED)
            .vbr(6, code)
            .vbr(6, numbers.len() as u32);
        for &n in numbers {
            self.vbr(6, n);
        }
        self
    }
    /// A block of attachments, entered at an odd place.
    fn attachments(&mut self, records: &[[u32; 3]]) -> &mut Self {
        let mut inner = Stream::default();
        for record in records {
            inner.record(3, ATTACHMENT, record);
        }
        self.block(inner)
    }
    fn block(&mut self, mut inner: Stream) -> &mut Self {
        inner.put(3, END_BLOCK).align();
        self.put(4, SUBBLOCK).vbr(8, ATTACHMENTS).vbr(4, 3).align();
        self.put(32, (inner.0.len() / 32) as u32);
        self.0.extend(inner.0);
        self
    }
    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0, |b, (k, &x)| b | u8::from(x) << k)
            })
            .collect()
    }
}

fn letters(kind: u32, name: &str) -> Vec<u32> {
    std::iter::once(kind)
        .chain(name.bytes().map(u32::from))
        .collect()
}

const PRECISE: u32 = 17;
/// The kind of `tbaa`.
const OTHER: u32 = 1;

/// A module's stream: the names of two kinds, then a function's attachments.
fn module(records: &[[u32; 3]]) -> Stream {
    let mut inner = Stream::default();
    for record in records {
        inner.record(3, ATTACHMENT, record);
    }
    module_of(inner)
}

fn module_of(attachments: Stream) -> Stream {
    let mut s = Stream::default();
    s.put(32, 0xDEC0_4342).put(5, 0);
    s.record(3, 6, &letters(16, "dx.controlflow"));
    s.record(3, 6, &letters(PRECISE, "dx.precise"));
    s.put(7, 0).block(attachments).put(4, 0).align();
    s
}

/// The stream of a program with two marks, for the tests of [`super::super::by_hand`].
pub(in crate::shader_replace) fn marked() -> Vec<u8> {
    module(&[[7, PRECISE, 19], [900, PRECISE, 19]]).bytes()
}

fn container(stream: &[u8]) -> Vec<u8> {
    super::super::by_hand::tests::container(stream, &[])
}

/// What the attachments of `container` say: instruction and kind.
fn said(container: &[u8]) -> Vec<(u32, u32)> {
    let at = container
        .windows(4)
        .position(|w| w == b"BC\xc0\xde")
        .unwrap();
    let mut bytes = container[at..].to_vec();
    let bits = Bits { bytes: &mut bytes };
    let enter = (32..bits.len())
        .find(|&at| marks(&bits, at, PRECISE).is_some_and(|m| !m.is_empty()))
        .unwrap();
    let (_, at) = bits.vbr(enter + 4, 8).unwrap();
    let mut at = bits.vbr(at, 4).unwrap().1.next_multiple_of(32) + 32;
    let mut said = Vec::new();
    while bits.read(at, 3).unwrap().0 == UNABBREVIATED {
        let next = bits.vbr(bits.vbr(at + 3, 6).unwrap().1, 6).unwrap().1;
        let (instruction, next) = bits.vbr(next, 6).unwrap();
        let (kind, next) = bits.vbr(next, 6).unwrap();
        at = bits.vbr(next, 6).unwrap().1;
        said.push((instruction, kind));
    }
    said
}

#[test]
fn every_mark_goes_to_the_first_instruction_and_nothing_else_changes() {
    // One, two and three groups of an instruction's number, and a read of group memory between.
    let records = [
        [7, PRECISE, 19],
        [40, OTHER, 3],
        [900, PRECISE, 19],
        [3426, PRECISE, 41],
    ];
    let strict = container(&module(&records).bytes());
    assert_eq!(
        said(&strict),
        [(7, PRECISE), (40, OTHER), (900, PRECISE), (3426, PRECISE)]
    );
    let (free, marks) = without_marks(&strict).unwrap();
    assert_eq!(marks, 3);
    assert_eq!(
        said(&free),
        [(0, PRECISE), (40, OTHER), (0, PRECISE), (0, PRECISE)]
    );
    // The same length, and besides the digest only the bits of three numbers.
    assert_eq!(free.len(), strict.len());
    let differ = strict[20..]
        .iter()
        .zip(&free[20..])
        .map(|(a, b)| (a ^ b).count_ones())
        .sum::<u32>();
    let set = |n: u32| n.count_ones();
    assert_eq!(differ, set(7) + set(900) + set(3426));
    assert_eq!(free[4..20], jaxe_shader::emit::container_digest(&free));
    // Once off, they stay off.
    assert_eq!(without_marks(&free).unwrap().0, free);
}

#[test]
fn a_container_written_otherwise_is_left_alone() {
    let made = |s: &Stream| without_marks(&container(&s.bytes()));
    assert!(made(&module(&[[7, PRECISE, 19]])).is_some(), "the control");
    assert!(made(&module(&[[7, OTHER, 3]])).is_none(), "no marks");
    assert!(
        made(&module(&[[7, PRECISE, 19], [8, KINDS, 3]])).is_none(),
        "a kind that is none"
    );
    // (With another thing on the same instruction the mark cannot go alone.)
    let more = |kinds: [u32; 2]| {
        let mut inner = Stream::default();
        inner.record(3, ATTACHMENT, &[7, kinds[0], 19, kinds[1], 3]);
        inner.record(3, ATTACHMENT, &[9, PRECISE, 19]);
        made(&module_of(inner))
    };
    assert!(more([OTHER, 16]).is_some_and(|(_, marks)| marks == 1));
    assert!(more([OTHER, PRECISE]).is_none(), "two on one instruction");
    let mut two = module(&[[7, PRECISE, 19]]);
    two.attachments(&[[9, PRECISE, 19]]);
    assert!(made(&two).is_none(), "two functions");
    let mut unnamed = Stream::default();
    unnamed
        .put(32, 0xDEC0_4342)
        .attachments(&[[7, PRECISE, 19]]);
    assert!(made(&unnamed).is_none(), "no such kind");
    // Cut short anywhere: never a panic, never a half-made one.
    let whole = module(&[[7, PRECISE, 19], [900, PRECISE, 19]]).bytes();
    for len in (4..whole.len() - 4).step_by(4) {
        assert!(without_marks(&container(&whole[..len])).is_none(), "{len}");
    }
    assert!(without_marks(b"DXBC").is_none());
}
