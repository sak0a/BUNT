use super::*;
use crate::hostmem::Pool;
use crate::indirect::MESH;

const DRAW: u32 = 0;
const INDEXED: u32 = 1;

/// Whether a record is past the limits, by the numbers themselves.
fn past(kind: u32, [x, y, z]: [u32; 3]) -> bool {
    let all = |sides: &[u32]| sides.iter().map(|&n| u128::from(n)).product::<u128>();
    if kind <= INDEXED {
        all(&[x, y]) > u128::from(OF_A_DRAW) || (x >= OF_AN_INSTANCE && y != 0)
    } else {
        all(&[x, y, z]) > u128::from(GROUPS)
    }
}

#[test]
fn dispatches_are_looked_at_with_one_and_draws_only_with_two() {
    for value in [None, Some(""), Some("0"), Some("on"), Some("3")] {
        let mode = Mode::of(value);
        assert!([DRAW, INDEXED, DISPATCH, MESH].iter().all(|&kind| !mode.takes(kind)), "{value:?}");
    }
    let taken = |value| [DRAW, INDEXED, DISPATCH, MESH].map(|kind| Mode::of(Some(value)).takes(kind));
    assert_eq!(taken(" 1 "), [false, false, true, false]);
    assert_eq!(taken("2"), [true; 4]);
    assert!(!takes(DISPATCH), "off in a run that does not ask");
}

/// The limits in the shader are the ones here.
#[test]
fn the_shader_has_the_same_limits_and_compiles() {
    for (name, value) in [("GROUPS", "1u << 20"), ("OF_AN_INSTANCE", "1u << 23"), ("OF_A_DRAW", "1u << 26"), ("LARGE_GROUPS", "1u << 17"), ("LARGE_DRAW", "1u << 20"), ("ROWS", "64")] {
        assert!(SHADER.contains(&format!("static const uint {name} = {value};")), "{name}");
    }
    assert_eq!((GROUPS, OF_AN_INSTANCE, OF_A_DRAW, ROWS, WORDS), (1 << 20, 1 << 23, 1 << 26, 64, 8));
    assert_eq!((LARGE_GROUPS, LARGE_DRAW), (1 << 17, 1 << 20));
    let mut code = None;
    let mut errors = None;
    // SAFETY: a text and names that live through the call, and places of ours.
    let made = unsafe {
        windows::Win32::Graphics::Direct3D::Fxc::D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    // (Some of Wine's compilers take no such text, the clamp's as little.)
    if made.as_ref().is_err_and(|e| e.code() == windows::Win32::Foundation::E_NOTIMPL) {
        return;
    }
    let errors = || {
        let errors: windows::Win32::Graphics::Direct3D::ID3DBlob = errors?;
        // SAFETY: the text's own bytes.
        let text = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize()) };
        Some(String::from_utf8_lossy(text).into_owned())
    };
    assert!(made.is_ok() && code.is_some(), "{:?}", errors());
}

#[test]
fn each_program_is_named_once_with_what_it_asked_for() {
    let mut words = vec![0u32; WORDS * (1 + 2 * ROWS)];
    let mut said = BTreeSet::new();
    assert!(lines(|at| words[at], |p| said.insert(p)).is_empty(), "nothing left out");
    words[WORDS * 5..WORDS * 6].copy_from_slice(&[0x4cdd_99d4, 0x307e_048e, 1, DISPATCH + 1, 70_000, 3, 65_535, u32::MAX]);
    // A row the card is still at has no kind yet.
    let large = WORDS * (1 + ROWS + 3);
    words[large..large + WORDS].copy_from_slice(&[0xffee_fd94, 0x5661_fc67, 1, 0, 0, 0, 0, 0]);
    assert_eq!(
        lines(|at| words[at], |p| said.insert(p)),
        ["indirect guard: left out a dispatch of 70000 x 3 x 65535 groups by program 307e048e4cdd99d4, 1 so far"]
    );
    words[WORDS * 5 + 2] = 40;
    words[large + 3] = DRAW + 1;
    words[large + 4..large + 8].copy_from_slice(&[6, 1_000_000, 1, 6_000_000]);
    assert_eq!(
        lines(|at| words[at], |p| said.insert(p)),
        ["indirect guard: let run a draw of 6 vertices, 1000000 instances, by program 5661fc67ffeefd94, 1 so far"]
    );
    assert!(lines(|at| words[at], |p| said.insert(p)).is_empty());
    assert_eq!(lines(|at| words[at], |_| true).len(), 2, "all of it at the end");
}

/// `cargo test -p jaxe-gpu --lib indirect::guard -- --ignored --test-threads=1`, on any device:
/// what the card makes of a record is what the numbers say, and what runs is that.
mod on_a_device {
    use super::*;

    fn upload(words: &[u32]) -> ID3D12Resource {
        let (buffer, data) = host().unwrap().upload_buffer(Pool::Upload, 4 * words.len() as u64).unwrap();
        // SAFETY: a mapping of that many bytes, that nothing else has.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), data.cast(), words.len()) };
        buffer
    }

    /// The `words` at `from` after `record` ran.
    fn after(words: usize, record: impl FnOnce(&HostList) -> (ID3D12Resource, u64)) -> Vec<u32> {
        let host = host().unwrap();
        let back = host.read_back_buffer(Pool::ReadBack, 4 * words as u64).unwrap();
        let list = host.new_list().unwrap();
        let (from, at) = record(&list);
        crate::barriers::wait(&list, crate::barriers::Wait::CopyBefore);
        // SAFETY: an open list and live buffers.
        unsafe { list.list.CopyBufferRegion(&back, 0, &from, at, 4 * words as u64) };
        list.note_gpu_work();
        list.close();
        host.execute(&[&list]);
        let mut data = std::ptr::null_mut();
        // SAFETY: a mapping of that many bytes, which the card has written.
        unsafe {
            back.Map(0, None, Some(&mut data)).unwrap();
            let out = std::slice::from_raw_parts(data.cast::<u32>(), words).to_vec();
            back.Unmap(0, None);
            out
        }
    }

    const SIDES: [u32; 14] =
        [0, 1, 2, 3, 1_023, 1_024, 1_025, 65_535, 65_536, GROUPS - 1, GROUPS, GROUPS + 1, OF_AN_INSTANCE, u32::MAX];

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_record_is_copied_as_it_is_or_as_nothing() {
        for (kind, words) in [(DRAW, 4), (INDEXED, 5), (DISPATCH, 3), (DISPATCH, 5), (MESH, 3)] {
            let mut given = vec![7; 3];
            let mut wanted = Vec::new();
            for (x, y, z) in SIDES.iter().flat_map(|&x| SIDES.iter().flat_map(move |&y| SIDES.map(|z| (x, y, z)))) {
                let mut record = vec![x, y, z];
                record.extend((3..words as u32).map(|i| i + 1_000));
                given.extend(&record[..words]);
                if past(kind, [x, y, z]) {
                    record[..2].fill(0);
                    if kind > INDEXED {
                        record.fill(0);
                    }
                }
                wanted.push(record);
            }
            let records = wanted.len() as u32;
            let source = upload(&given);
            let before = [guard().unwrap().read(0), records];
            let made = after(words * records as usize, |list| {
                checked(list, (&source, 12), (kind, 4 * words as u32, records), None, "00000000000000ab").unwrap()
            });
            for (at, want) in wanted.iter().enumerate() {
                let asked = &given[3 + at * words..][..words];
                assert_eq!(&made[at * words..][..words], want, "kind {kind} {asked:?}");
            }
            let out = wanted.iter().zip(0..).filter(|(_, at)| {
                let asked = &given[3 + at * words..];
                past(kind, [asked[0], asked[1], asked[2]])
            });
            assert_eq!(guard().unwrap().read(0) - before[0], out.count() as u32, "kind {kind}");
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn records_past_the_titles_count_are_not_looked_at() {
        let mut given = vec![u32::MAX; 3 * 70];
        given[..3].copy_from_slice(&[5, 6, 7]);
        let source = upload(&given);
        for (count, out) in [(0, 0), (1, 0), (2, 1), (70, 69), (5_000, 69)] {
            let counter = upload(&[9, count]);
            let before = guard().unwrap().read(0);
            after(3, |list| checked(list, (&source, 0), (DISPATCH, 12, 70), Some((&counter, 4)), "1").unwrap());
            assert_eq!(guard().unwrap().read(0) - before, out, "a count of {count}");
        }
    }

    /// Counts the groups that run.
    const COUNTS: &str = "RWStructuredBuffer<uint> ran : register(u0);
        [numthreads(1, 1, 1)] void main() { uint was; InterlockedAdd(ran[0], 1u, was); }";

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_dispatch_past_the_limit_does_not_run_and_the_next_one_does() {
        let host = host().unwrap();
        let counts = make_from(&host.device, COUNTS).unwrap();
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: 12,
            NumArgumentDescs: 1,
            pArgumentDescs: &argument,
            NodeMask: 0,
        };
        let mut signature: Option<ID3D12CommandSignature> = None;
        // SAFETY: a description that lives through the call.
        unsafe { host.device.CreateCommandSignature(&desc, None, &mut signature) }.unwrap();
        let signature = signature.unwrap();
        // One group more than fits, and the most that do.
        let [foreign, fits] = [[1_025, 1_024, 1], [1_024, 1_024, 1]];
        let source = upload(&[foreign, fits].concat());
        let nothing = upload(&[0]);
        let ran = |guarded: bool, at: u64| {
            let counter = host.uav_buffer(Pool::Bind, 4).unwrap();
            after(1, |list| {
                // SAFETY: an open list and live buffers.
                unsafe { list.list.CopyBufferRegion(&counter, 0, &nothing, 0, 4) };
                crate::barriers::wait(list, crate::barriers::Wait::CopyAfter);
                let own = (&source, at);
                let copy = guarded.then(|| checked(list, own, (DISPATCH, 12, 1), None, "307e048e4cdd99d4").unwrap());
                let (from, at) = crate::indirect::checked_or_own(copy, own);
                // SAFETY: an open list and live objects.
                unsafe {
                    let l = &list.list;
                    l.SetComputeRootSignature(&counts.root);
                    l.SetPipelineState(&counts.pso);
                    l.SetComputeRootUnorderedAccessView(3, counter.GetGPUVirtualAddress());
                    l.ExecuteIndirect(&signature, 1, &*from, at, None, 0);
                }
                list.note_gpu_work();
                (counter.clone(), 0)
            })[0]
        };
        assert_eq!([ran(false, 0), ran(false, 12)], [1_025 * 1_024, GROUPS], "as the title made them");
        assert_eq!([ran(true, 0), ran(true, 12)], [0, GROUPS]);
        let lines = lines(|at| guard().unwrap().read(at), |_| true);
        let of: Vec<_> = lines.iter().filter(|l| l.contains("307e048e4cdd99d4")).collect();
        assert!(
            matches!(of[..], [out, run] if out.contains("left out a dispatch of 1025 x 1024 x 1 groups")
                && run.contains("let run a dispatch of 1024 x 1024 x 1 groups")),
            "{lines:?}"
        );
    }
}
