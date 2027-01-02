use super::*;

#[test]
#[ignore = "isolated RDNA4 debug device with at least 12 GiB free and direct geometry"]
fn geometry_growth_uses_prepared_blocks_then_copies() {
    check_geometry_growth(4);
}

#[test]
#[ignore = "isolated RDNA4 debug device with at least 12 GiB free and direct geometry"]
fn geometry_trim_preserves_live_mapping_and_never_replenishes() {
    check_geometry_growth(1);
}

#[test]
#[ignore = "isolated RDNA4 debug device with direct geometry disabled"]
fn geometry_growth_without_direct_uses_only_copies() {
    check_geometry_growth(0);
}

fn check_geometry_growth(direct_blocks: usize) {
    use crate::queues::GRAPHICS;
    const SIZE: u64 = 256;
    let gpu = host().unwrap();
    assert!(gpu.messages.is_some() && gpu.is_rdna4());
    let resources = crate::pieces::test_geometry_growth(direct_blocks);
    let copies = crate::pieces::take();
    assert_eq!(copies.len(), resources.len() - direct_blocks);
    let bytes = SIZE * resources.len() as u64;
    let result = gpu.read_back_buffer(Pool::ReadBack, bytes).unwrap();
    let mut submitted = gpu.submitted.lock().unwrap();
    let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
    gpu.send_piece_copies(number, &copies);
    gpu.flush_layer_lists();
    gpu.behind_copies(GRAPHICS);
    let (lease, list) = gpu.small_list_of(crate::allocators::DIRECT).unwrap();
    // SAFETY: all five source spans and the result outlive the fence.
    unsafe {
        for (i, source) in resources.iter().enumerate() {
            list.CopyBufferRegion(&result, SIZE * i as u64, source, 0, SIZE);
        }
        list.Close().unwrap();
    }
    lease.closed();
    let done = gpu.send_lists(&mut submitted, GRAPHICS, &[Some(list.cast().unwrap())]).unwrap();
    // SAFETY: a null event blocks until completion. Only read the copied range.
    unsafe {
        gpu.fences[GRAPHICS].SetEventOnCompletion(done, HANDLE::default()).unwrap();
        gpu.device.GetDeviceRemovedReason().unwrap();
        let mut ptr = std::ptr::null_mut();
        result.Map(0, None, Some(&mut ptr)).unwrap();
        let got = std::slice::from_raw_parts(ptr.cast::<u8>(), bytes as usize).to_vec();
        result.Unmap(0, None);
        for (i, chunk) in got.chunks_exact(SIZE as usize).enumerate() {
            assert!(chunk.iter().all(|&b| b == (i + 1) as u8), "block {i}");
        }
    }
    FINISHED.store(number, Ordering::Release);
    bury(number);
    assert_eq!(gpu.log_messages(), None);
    assert_eq!(*gpu.first_validation_error.lock().unwrap(), None);
}

/// Reproduce #739 on two real 64 KiB tiles. The debug layer tracks the whole
/// resource, not just the destination range of the upload. Only room is mocked.
#[test]
#[ignore = "isolated RDNA4 device with BUNT_D3D12_DEBUG=1 and separate copy queue"]
fn idle_unmap_orders_later_upload_to_live_geometry() {
    exercise_idle_geometry(1, 1, true);
}

#[test]
#[ignore = "isolated RDNA4 device with the debug layer and folded uploads"]
fn geometry_batches_survive_repeated_idle_unmaps() {
    exercise_idle_geometry(4, 32, true);
}

#[test]
#[ignore = "isolated RDNA4 device with the debug layer and separate copy queue"]
fn ample_room_keeps_geometry_mapped_without_extra_signals() {
    exercise_idle_geometry(1, 32, false);
}

fn exercise_idle_geometry(rounds: usize, batch: u64, pressure: bool) {
    use crate::queues::{COMPUTE, GRAPHICS};
    use crate::sparse::{self, Class, Sparse};
    use std::time::{Duration, Instant};
    const TILE: u64 = 65536;

    let gpu = host().unwrap();
    assert!(gpu.is_rdna4() && gpu.messages.is_some() && !gpu.direct_uploads);
    let mut timeline = gpu.submitted.lock().unwrap();
    assert_eq!(started(), finished());
    let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
    let geo = Sparse::new(2 * TILE, TILE, D3D12_RESOURCE_STATE_COMMON, Class::Geometry).unwrap();
    let retired = geo.span(0, TILE).unwrap();
    let live = geo.span(TILE, TILE).unwrap();
    let phases = rounds * 4;
    let width = TILE / phases as u64;
    let expected: Vec<u8> = (0..TILE).map(|i| (1 + i / width) as u8).collect();
    let (upload, bytes) = gpu.upload_buffer(Pool::Upload, TILE).unwrap();
    let result = gpu.read_back_buffer(Pool::ReadBack, TILE).unwrap();
    // SAFETY: CPU owns the mapped upload until the first copy.
    unsafe {
        std::ptr::copy_nonoverlapping(expected.as_ptr(), bytes, expected.len());
        upload.Unmap(0, None);
    }
    sparse::send(gpu);
    gpu.signal(&mut timeline, COMPUTE).unwrap();
    assert!(!gpu.uploads_on_graphics());
    let copy_before = gpu.copy_sent.load(Ordering::Acquire);
    let mut restored = retired;
    // Give each phase a distinct slice and pattern so later uploads cannot
    // cover for a missed write. Each phase can also be split into a batch.
    let unit = width / batch;
    let send = |phase: usize| {
        let writes: Vec<_> = (0..batch)
            .map(|i| {
                let offset = phase as u64 * width + i * unit;
                CopyUp {
                    class: CopyClass::Pieces,
                    to: geo.resource().clone(),
                    from: upload.clone(),
                    offset,
                    at: TILE + offset,
                    len: unit,
                }
            })
            .collect();
        gpu.send_piece_copies(number, &writes);
    };
    let batches = COPY_STATS[0].load(Ordering::Relaxed);
    let _scope = LayerSendScope::new(rounds > 1 && coalesce_layer());
    let initial = gpu.tiles_sent.load(Ordering::Relaxed);
    let mut signals = Vec::new();
    for round in 0..rounds {
        let phase = 4 * round;
        send(phase);
        #[cfg(not(feature = "diagnostics"))]
        let changes = sparse::totals(Class::Geometry).0[5];
        #[cfg(feature = "diagnostics")]
        let _ = sparse::counts(Class::Geometry);
        drop(restored);
        std::thread::sleep(Duration::from_millis(2100));
        crate::cardmem::set_room(Some(if pressure { 0 } else { 4 << 30 }));
        send(phase + 1);
        #[cfg(not(feature = "diagnostics"))]
        assert_eq!(
            sparse::totals(Class::Geometry).0[5],
            changes + u64::from(pressure)
        );
        #[cfg(feature = "diagnostics")]
        assert_eq!(sparse::counts(Class::Geometry).unmaps, u64::from(pressure));
        send(phase + 2);
        restored = geo.span(0, TILE).unwrap();
        send(phase + 3);
        signals.push(gpu.tiles_sent.load(Ordering::Relaxed));
    }
    assert_eq!(
        COPY_STATS[0].load(Ordering::Relaxed) - batches,
        phases as u64
    );
    gpu.flush_layer_lists();
    gpu.behind_copies(GRAPHICS);
    let copy_after = gpu.copy_sent.load(Ordering::Acquire);
    // Non-geometry uploads still use the independent copy queue after compute.
    let other = gpu.uav_buffer(Pool::Copies, TILE).unwrap();
    gpu.copy_send_same(number, CopyClass::Object, &other, &[(&upload, 0, 0, TILE)]);
    gpu.behind_copies(GRAPHICS);
    assert!(gpu.copy_sent.load(Ordering::Acquire) > copy_after);
    let (lease, commands) = gpu.small_list_of(crate::allocators::DIRECT).unwrap();
    // SAFETY: live span held and copy completed before this readback runs.
    unsafe {
        commands.CopyBufferRegion(&result, 0, geo.resource(), TILE, TILE);
        commands.Close().unwrap();
    }
    lease.closed();
    let target = gpu
        .send_lists(&mut timeline, GRAPHICS, &[Some(commands.cast().unwrap())])
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    // SAFETY: all resources outlive completion. Map only after checking device health.
    unsafe {
        while gpu.fences[GRAPHICS].GetCompletedValue() < target {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        gpu.device.GetDeviceRemovedReason().unwrap();
        let mut ptr = std::ptr::null_mut();
        result.Map(0, None, Some(&mut ptr)).unwrap();
        let matched =
            std::slice::from_raw_parts(ptr.cast::<u8>(), TILE as usize) == expected.as_slice();
        result.Unmap(0, None);
        assert!(matched);
    }
    FINISHED.store(number, Ordering::Release);
    bury(number);
    eprintln!(
        "{}: geometry copy fence {copy_before} -> {copy_after}, readback OK",
        gpu.adapter_name()
    );
    let error = gpu.log_messages();
    assert_eq!(gpu.first_validation_error.lock().unwrap().clone(), None);
    assert_eq!(error, None);
    assert!(
        copy_after > copy_before,
        "geometry stopped using the copy queue"
    );
    assert_eq!(initial, 0, "mapping new pages should not wait for graphics");
    for (i, value) in signals.into_iter().enumerate() {
        assert_eq!(value, if pressure { i as u64 + 1 } else { 0 });
    }
    let expected_signals = if pressure { rounds as u64 } else { 0 };
    assert_eq!(gpu.tiles_sent.load(Ordering::Relaxed), expected_signals);
    assert_eq!(gpu.tiles_waited.load(Ordering::Relaxed), expected_signals);
    drop((live, restored));
}

/// The second sparse send in submit() may have no piece upload to carry
/// the copy fence. Both consumers must still observe the mapping.
#[test]
#[ignore = "isolated RDNA4 debug device with BUNT_COPY_ON_GRAPHICS=1"]
fn geometry_mapping_without_upload_orders_both_consumers() {
    use crate::queues::{COMPUTE, GRAPHICS};
    use crate::sparse::{self, Class, Sparse};
    let gpu = host().unwrap();
    assert!(gpu.is_rdna4() && gpu.messages.is_some() && !gpu.direct_uploads);
    assert!(gpu.uploads_on_graphics());
    let _guard = gpu.submitted.lock().unwrap();
    let geo = Sparse::new(65536, 65536, D3D12_RESOURCE_STATE_COMMON, Class::Geometry).unwrap();
    let _live = geo.span(0, 65536).unwrap();
    let before = gpu.copy_sent.load(Ordering::Acquire);
    sparse::send(gpu);
    gpu.behind_copies(COMPUTE);
    gpu.behind_copies(GRAPHICS);
    let sent = gpu.copy_sent.load(Ordering::Acquire);
    assert_eq!(sent, before + 1);
    let waited = gpu.copy_waited.lock().unwrap();
    assert_eq!(waited[GRAPHICS], sent);
    assert_eq!(waited[COMPUTE], sent);
    drop(waited);
    // SAFETY: wait for the queue to finish using the test buffer before drop.
    unsafe {
        gpu.copy_fence
            .SetEventOnCompletion(sent, HANDLE::default())
            .unwrap();
        gpu.device.GetDeviceRemovedReason().unwrap();
    }
    assert_eq!(gpu.log_messages(), None);
    assert_eq!(gpu.first_validation_error.lock().unwrap().clone(), None);
}

/// Lists for `queue` that fill tile `tile` of the reserved buffer `to` with `value`, `times`
/// over, through a view of that tile alone; and what they need until they have run.
#[allow(clippy::type_complexity)]
fn tile_writer(
    h: &Host,
    queue: usize,
    to: &ID3D12Resource,
    tile: u64,
    (value, times): (u32, usize),
) -> (crate::allocators::Lease, ID3D12GraphicsCommandList, [ID3D12DescriptorHeap; 2]) {
    let words = u64::from(D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES) / 4;
    let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS,
        ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Buffer: D3D12_BUFFER_UAV {
                FirstElement: tile * words,
                NumElements: words as u32,
                Flags: D3D12_BUFFER_UAV_FLAG_RAW,
                ..Default::default()
            },
        },
    };
    let (lease, list) = h.small_list_of(crate::queues::allocator_kind(queue)).unwrap();
    // SAFETY: live objects of our device; the view lies in the buffer and names a mapped tile.
    unsafe {
        let heaps = [D3D12_DESCRIPTOR_HEAP_FLAG_NONE, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE].map(|flags| {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: flags,
                NodeMask: 0,
            };
            let heap: ID3D12DescriptorHeap = h.device.CreateDescriptorHeap(&desc).unwrap();
            let at = heap.GetCPUDescriptorHandleForHeapStart();
            h.device.CreateUnorderedAccessView(to, None, Some(&view), at);
            heap
        });
        let (cpu, gpu) = (heaps[0].GetCPUDescriptorHandleForHeapStart(), heaps[1].GetGPUDescriptorHandleForHeapStart());
        let one_by_one = D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(None),
                }),
            },
        };
        list.SetDescriptorHeaps(&[Some(heaps[1].clone())]);
        for _ in 0..times {
            list.ClearUnorderedAccessViewUint(gpu, cpu, to, &[value; 4], &[]);
            list.ResourceBarrier(std::slice::from_ref(&one_by_one));
        }
        list.Close().unwrap();
        lease.closed();
        (lease, list, heaps)
    }
}

/// Until `fence` has reached `value`, at most `ms` milliseconds: whether it has.
fn reached(fence: &ID3D12Fence, value: u64, ms: u64) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    loop {
        // SAFETY: a plain query.
        if unsafe { fence.GetCompletedValue() } >= value {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// `to`'s tiles `[0, tiles)` as the card has them, behind all that was sent.
fn tiles_back(h: &Host, submitted: &mut [u64; 2], to: &ID3D12Resource, tiles: u64) -> Vec<u32> {
    use crate::queues::GRAPHICS;
    let bytes = tiles * u64::from(D3D12_TILED_RESOURCE_TILE_SIZE_IN_BYTES);
    let back = h.read_back_buffer(Pool::ReadBack, bytes).unwrap();
    let (lease, list) = h.small_list_of(crate::allocators::DIRECT).unwrap();
    h.behind_copies(GRAPHICS);
    // SAFETY: the buffers are held past the fence, and the tiles read are mapped.
    unsafe {
        list.CopyBufferRegion(&back, 0, to, 0, bytes);
        list.Close().unwrap();
        lease.closed();
        let end = h.send_lists(submitted, GRAPHICS, &[Some(list.cast().unwrap())]).unwrap();
        assert!(reached(&h.fences[GRAPHICS], end, 20_000), "the read back did not end");
        h.device.GetDeviceRemovedReason().unwrap();
        let mut mapped = std::ptr::null_mut();
        back.Map(0, None, Some(&mut mapped)).unwrap();
        let words = std::slice::from_raw_parts(mapped.cast::<u32>(), bytes as usize / 4).to_vec();
        back.Unmap(0, None);
        words
    }
}

fn no_message(h: &Host) {
    let error = h.log_messages();
    assert_eq!(h.first_validation_error.lock().unwrap().clone(), None);
    assert_eq!(error, None);
    eprintln!("debug layer: {}", if h.messages.is_some() { "silent" } else { "not there" });
}

/// Lists that write tile 1 of a reserved buffer stand on a queue, held up by a fence of the
/// CPU's. A mapping of tile 0 sent then does not run before them: shown by the fence behind it,
/// so without the debug layer too. With it, message 1047 has no reason either.
#[test]
#[ignore = "isolated D3D12 device with tiled resources tier 2, best with BUNT_D3D12_DEBUG=1"]
fn a_tile_is_not_mapped_before_a_held_up_write_of_its_buffer() {
    use crate::queues::{COMPUTE, GRAPHICS};
    use crate::sparse::{self, Class, Sparse};
    const TILE: u64 = 65536;
    let h = host().expect("D3D12");
    let on_copy = h.geometry_on_copy();
    let mut submitted = h.submitted.lock().unwrap();
    assert_eq!(started(), finished());
    let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
    let mut kept = Vec::new();
    for writer in [GRAPHICS, COMPUTE] {
        let geo = Sparse::new(2 * TILE, TILE, D3D12_RESOURCE_STATE_COMMON, Class::Geometry).unwrap();
        // What a mapping sent now has to have run first, if anything: its fence and value.
        let map = |submitted: &mut [u64; 2]| {
            sparse::send(h);
            h.signal_copies();
            if on_copy {
                (h.copy_fence.clone(), h.copy_sent.load(Ordering::Acquire))
            } else {
                (h.fences[GRAPHICS].clone(), h.signal(submitted, GRAPHICS).unwrap())
            }
        };
        let written = geo.span(TILE, TILE).unwrap();
        let (fence, value) = map(&mut submitted);
        // Nothing in the air: a mapping runs at once. (The control, and the time one takes.)
        let sent = std::time::Instant::now();
        assert!(reached(&fence, value, 10_000), "a mapping with nothing ahead of it did not run");
        let hold = 300 + 4 * sent.elapsed().as_millis() as u64;

        // SAFETY: a fence of our own, signalled below whatever comes out.
        let gate: ID3D12Fence = unsafe { h.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
        let (lease, list, heaps) = tile_writer(h, writer, geo.resource(), 1, (0x5a5a_0001, 1));
        h.behind_copies(writer);
        // SAFETY: our queue and fence.
        unsafe { h.queues[writer].Wait(&gate, 1) }.unwrap();
        let end = h.send_lists(&mut submitted, writer, &[Some(list.cast().unwrap())]).unwrap();
        let buffer = geo.resource().as_raw() as usize;
        line().line.push(stand_in::flight(writer, end, &[buffer]));

        let taken = geo.span(0, TILE).unwrap();
        let (fence, value) = map(&mut submitted);
        let ahead = reached(&fence, value, hold);
        // SAFETY: our fence.
        unsafe { gate.Signal(1) }.unwrap();
        assert!(reached(&h.fences[writer], end, 20_000), "the write did not end");
        assert!(reached(&fence, value, 20_000), "the mapping did not end");
        assert!(!ahead, "the mapping ran ahead of a write of queue {writer} to its buffer");

        // The mapping is there and the write is whole.
        let (src, ptr) = h.upload_buffer(Pool::Upload, TILE).unwrap();
        // SAFETY: mapped for the whole tile, before any use on the card.
        unsafe {
            std::slice::from_raw_parts_mut(ptr.cast::<u32>(), TILE as usize / 4).fill(0x5a5a_0000);
            src.Unmap(0, None);
        }
        h.copy_send_same(number, CopyClass::Pieces, geo.resource(), &[(&src, 0, 0, TILE)]);
        let words = tiles_back(h, &mut submitted, geo.resource(), 2);
        let wrong = (0..words.len()).find(|i| words[*i] != 0x5a5a_0000 + (i * 4) as u32 / TILE as u32);
        assert_eq!(wrong, None, "the first wrong word");
        kept.push((geo, written, taken, lease, list, heaps, src));
    }
    line().line.clear();
    FINISHED.store(number, Ordering::Release);
    bury(number);
    no_message(h);
}

/// The same with writes that run: tile after tile is mapped and filled while lists fill the
/// first tile again and again. A write lost or a page not there shows in the bytes or as a lost
/// device, without the debug layer. (That it shows nothing is no proof of the order: the test
/// above has that.)
#[test]
#[ignore = "isolated D3D12 device with tiled resources tier 2, best with BUNT_D3D12_DEBUG=1"]
fn tiles_mapped_while_another_is_written_leave_every_byte_right() {
    use crate::queues::{COMPUTE, GRAPHICS};
    use crate::sparse::{self, Class, Sparse};
    const TILE: u64 = 65536;
    const ROUNDS: u64 = 64;
    let h = host().expect("D3D12");
    let mut submitted = h.submitted.lock().unwrap();
    assert_eq!(started(), finished());
    let number = STARTED.fetch_add(1, Ordering::AcqRel) + 1;
    let (src, ptr) = h.upload_buffer(Pool::Upload, ROUNDS * TILE).unwrap();
    // SAFETY: mapped for its whole size, before any use on the card.
    unsafe {
        let words = std::slice::from_raw_parts_mut(ptr.cast::<u32>(), (ROUNDS * TILE / 4) as usize);
        for (i, w) in words.iter_mut().enumerate() {
            *w = i as u32;
        }
        src.Unmap(0, None);
    }
    let mut kept = Vec::new();
    for writer in [GRAPHICS, COMPUTE] {
        let geo =
            Sparse::new((1 + ROUNDS) * TILE, TILE, D3D12_RESOURCE_STATE_COMMON, Class::Geometry).unwrap();
        let mut spans = vec![geo.span(0, TILE).unwrap()];
        sparse::send(h);
        let mut running = 0;
        for round in 0..ROUNDS {
            let value = 0xb000_0000 + round as u32;
            let (lease, list, heaps) = tile_writer(h, writer, geo.resource(), 0, (value, 2_000));
            h.behind_copies(writer);
            let end = h.send_lists(&mut submitted, writer, &[Some(list.cast().unwrap())]).unwrap();
            line().line.push(stand_in::flight(writer, end, &[geo.resource().as_raw() as usize]));
            spans.push(geo.span((1 + round) * TILE, TILE).unwrap());
            sparse::send(h);
            // SAFETY: a plain query.
            running += u64::from(unsafe { h.fences[writer].GetCompletedValue() } < end);
            let at = (1 + round) * TILE;
            h.copy_send_same(number, CopyClass::Pieces, geo.resource(), &[(&src, round * TILE, at, TILE)]);
            kept.push((lease, list, heaps));
        }
        let words = tiles_back(h, &mut submitted, geo.resource(), 1 + ROUNDS);
        let (first, rest) = words.split_at((TILE / 4) as usize);
        let last = 0xb000_0000 + (ROUNDS - 1) as u32;
        assert_eq!(first.iter().position(|&w| w != last), None, "the first wrong word of the tile written");
        assert_eq!(rest.iter().enumerate().position(|(i, &w)| w != i as u32), None, "of the tiles mapped");
        assert!(running * 2 >= ROUNDS, "{running} of {ROUNDS} mappings met a running write: too few to tell");
        eprintln!("queue {writer}: {running} of {ROUNDS} mappings were sent while the write ran");
        drop(spans);
        retire(geo);
    }
    line().line.clear();
    FINISHED.store(number, Ordering::Release);
    bury(number);
    no_message(h);
}
