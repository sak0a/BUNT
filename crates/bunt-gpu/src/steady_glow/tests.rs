use super::*;
use crate::host::transition;

#[test]
fn the_limit_is_in_what_the_filter_gives_out() {
    let of = |tint: f32, weighs: f32| limit_behind([tint, tint, tint, 1.0, 0.1, 0.1, 0.0, weighs]);
    assert!((of(1.0, 1.0) - 3.0).abs() < 1e-3 && (of(0.5, 2.0) - 0.75).abs() < 1e-3);
    // (What is not sound counts as one, and so do constants nobody could read.)
    assert!((of(f32::NAN, 0.0) - 3.0).abs() < 1e-3);
    assert_eq!(limit_behind([0.0; 8]), LIMIT);
}

#[test]
fn a_picture_is_halved_once_by_each_program_and_follows_the_one_before() {
    let mut course = Course::default();
    assert_eq!(course.halving(1), None, "there was no picture yet");
    course.picture(false);
    assert_eq!(course.halving(1), Some((0, true)), "nothing is known of any frame before");
    assert_eq!(course.halving(1), None, "one of each in a frame");
    assert_eq!(course.halving(0), Some((0, true)), "the other program's are by themselves");
    for n in 1..5 {
        course.picture(false);
        assert_eq!(course.halving(1), Some((n % 2, false)));
    }
    // A cut counts for each program's next one, also if that comes late.
    course.picture(true);
    course.picture(false);
    assert_eq!([1, 1, 1].map(|of| course.halving(of)), [Some((1, true)), Some((0, false)), None]);
    assert_eq!(course.halving(0), Some((1, true)));
    // A program that is not used for long comes back to two pictures at most.
    (0..9).for_each(|_| course.picture(false));
    assert_eq!((0..4).filter(|_| course.halving(2).is_some()).count(), 2);
}

#[test]
fn only_the_known_views_of_the_three_programs_are_taken() {
    assert_eq!(halves("84cab312955c0693"), Some(1));
    assert_eq!(halves("84cab312955c0694"), None);
    let used = |kind, word, slot| UsedResource {
        kind,
        root: RootType::Table,
        slot,
        table_offset_dwords: word,
        lower_bound: 0,
        stride: 0,
        dwords: 8,
        user_data: 0,
    };
    let all = [used(ResourceType::Srv, 8, 1), used(ResourceType::Uav, 16, 1), used(ResourceType::Cbv, 32, 1)];
    assert!(has_views(&all));
    for i in 0..3 {
        let mut other = all;
        other[i].slot = 0;
        assert!(!has_views(&other), "{i}");
    }
}

const SIZE: [u32; 2] = [640, 368];

fn half(v: f32) -> u16 {
    let v = v.clamp(0.0, 65000.0);
    if v < 6.2e-5 { 0 } else { ((v.to_bits() >> 13) - (112 << 10)) as u16 }
}

fn full(h: u16) -> f32 {
    if h & 0x7c00 == 0 { 0.0 } else { f32::from_bits((u32::from(h & 0x7fff) << 13) + 0x3800_0000) }
}

fn texture([width, height]: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { host().unwrap().device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.unwrap();
    made.unwrap()
}

/// Copies between `texture`, in `state` before and after, and a buffer of its rows.
fn copy(list: &HostList, texture: &ID3D12Resource, state: D3D12_RESOURCE_STATES, buffer: &ID3D12Resource, texel: u32, out: bool) {
    let [width, height] = extent(texture);
    // SAFETY: plain queries and copies within both, which the caller keeps until the list has run.
    unsafe {
        let format = texture.GetDesc().Format;
        let foot = D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: width, Height: height, Depth: 1, RowPitch: width * texel };
        let rows = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(buffer),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: foot } },
        };
        let whole = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let (to, from, other) = if out { (&rows, &whole, D3D12_RESOURCE_STATE_COPY_SOURCE) } else { (&whole, &rows, D3D12_RESOURCE_STATE_COPY_DEST) };
        list.list.ResourceBarrier(&[transition(texture, state, other)]);
        list.list.CopyTextureRegion(to, 0, 0, 0, from, None);
        list.list.ResourceBarrier(&[transition(texture, other, state)]);
    }
}

/// Halved pictures of our own, of which `light` says each texel's in a frame, through the steady glow: what comes out,
/// frame by frame. The motion says that all goes two texels of these to the right each frame.
fn glows(frames: usize, mut light: impl FnMut(usize, u32, u32) -> f32, mut each: impl FnMut(usize, &[f32], &[f32])) {
    let host = host().unwrap();
    assert!(in_place(&host.device, DXGI_FORMAT_R16G16B16A16_FLOAT));
    let (uav, srv) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE);
    let picture = texture(SIZE.map(|n| n * 2), DXGI_FORMAT_R16G16B16A16_FLOAT, uav);
    let motion = texture(SIZE, DXGI_FORMAT_R16G16_FLOAT, srv);
    let glow = texture(SIZE, DXGI_FORMAT_R16G16B16A16_FLOAT, uav);
    let texels = (SIZE[0] * SIZE[1]) as usize;
    let mut steady = Steady::new(SIZE.map(|n| n * 2)).unwrap();
    for frame in 0..frames {
        let (up, data) = host.upload_buffer(Pool::Upload, 8 * texels as u64).unwrap();
        let (ways, way) = host.upload_buffer(Pool::Upload, 4 * texels as u64).unwrap();
        let back = host.read_back_buffer(Pool::ReadBack, 8 * texels as u64).unwrap();
        let before: Vec<f32> = (0..texels as u32).map(|i| full(half(light(frame, i % SIZE[0], i / SIZE[0])))).collect();
        // SAFETY: fresh uploads of these bytes.
        unsafe {
            for (i, v) in before.iter().enumerate() {
                data.cast::<[u16; 4]>().add(i).write_unaligned([half(*v), half(*v), half(*v), half(1.0)]);
                way.cast::<[u16; 2]>().add(i).write_unaligned([half(2.0) | 0x8000, 0]);
            }
        }
        let list = host.new_list().unwrap();
        list.note_gpu_work();
        copy(&list, &motion, srv, &ways, 4, false);
        copy(&list, &glow, uav, &up, 8, false);
        steady.moved(&list, &picture, &motion, SIZE, [1.0; 2], frame == 0);
        assert!(steady.steady(&list, 1, &glow, LIMIT));
        assert!(!steady.steady(&list, 1, &glow, LIMIT), "one of each in a frame");
        copy(&list, &glow, uav, &back, 8, true);
        list.close();
        host.execute(&[&list]);
        let mut at = std::ptr::null_mut();
        // SAFETY: the list has run; memory of these texels.
        let after: Vec<f32> = unsafe {
            back.Map(0, None, Some(&mut at)).unwrap();
            let texels = std::slice::from_raw_parts(at.cast::<[u16; 4]>(), texels);
            let all = texels.iter().map(|t| (full(t[0]) + full(t[1])) / 2.0).collect();
            assert!(texels.iter().all(|t| t[3] == half(1.0)), "the fourth channel stays");
            back.Unmap(0, None);
            all
        };
        each(frame, &before, &after);
    }
    assert_eq!(host.log_messages(), None);
}

/// A lamp that goes along and jumps by half with every other frame, over a street and under a sky that does too.
#[test]
#[ignore = "D3D12 device"]
fn a_lamps_light_goes_smoothly_and_the_rest_stays_as_it_is() {
    let lamp = |frame: usize| [200 + 2 * frame as u32, 150];
    let mut lights = Vec::new();
    glows(
        40,
        |frame, x, y| {
            let [u, v] = lamp(frame);
            if x.abs_diff(u).pow(2) + y.abs_diff(v).pow(2) < 5 {
                // From the thirtieth frame on five times as bright.
                [1000.0, 1500.0][frame % 2] * if frame < 30 { 1.0 } else { 5.0 }
            } else if y >= 260 {
                20.0 + (frame % 2) as f32
            } else {
                0.01 + (x % 7) as f32 * 0.002
            }
        },
        |frame, before, after| {
            for (i, (b, a)) in before.iter().zip(after).enumerate() {
                let y = i as u32 / SIZE[0];
                if *b < 2.9 || y > 285 {
                    assert!((b - a).abs() <= b * 0.006, "frame {frame}, {} {y}: {b} and {a}", i as u32 % SIZE[0]);
                }
            }
            let [x, y] = lamp(frame);
            lights.push(after[(y * SIZE[0] + x) as usize]);
        },
    );
    let step = |v: &[f32]| v.windows(2).map(|w| (w[1] / w[0]).max(w[0] / w[1])).fold(1.0, f32::max);
    assert!(step(&lights[8..30]) < 1.08 && lights[..30].iter().all(|l| (980.0..1520.0).contains(l)), "{lights:?}");
    // It is no longer held back once it stays at its new light.
    assert!(lights[30] > 1900.0 && lights[39] > 4000.0, "{lights:?}");
}
