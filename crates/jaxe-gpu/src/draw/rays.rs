//! What `crate::ray_groups` is told of the title's dispatches: the views and numbers of those that sort rays.

use super::{Root, State};
use crate::pipeline::host::HostPipeline;
use crate::ray_groups::Bytes;

impl State {
    /// Behind a dispatch of `p`.
    #[inline]
    pub(super) fn rays_follow(&mut self, p: &HostPipeline) {
        if crate::ray_groups::on()
            && let Some(stage) = p.stages.first()
        {
            self.rays_behind(&stage.shader.hash);
        }
    }

    /// Behind a dispatch of `program`.
    fn rays_behind(&mut self, program: &str) {
        let mut rays = std::mem::take(&mut self.rays);
        rays.said = None;
        let roots = self.roots_ref(true);
        let numbers = |at: usize| match roots.get(at) {
            Some(Root::Constants(c)) => c.first_chunk().copied(),
            _ => None,
        };
        let view = |(table, place): (usize, u64)| {
            let Some(&Root::Table(table)) = roots.get(table) else { return None };
            let view = crate::descriptor::view(table.checked_add(place * 32)?)?;
            let (copy, title, len) = crate::descriptor::host::buffer_copy(&view)?;
            let len = len.min(copy.left(title));
            Some(Bytes { title, gpu: copy.gpu(title), len, own: copy.owned() })
        };
        rays.follow(program, numbers, view);
        self.rays = rays;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor;

    /// From the title's tables and root arguments to what the card counts ahead of a launch: memory of the card's alone,
    /// seen through views in two tables of one heap. Alone in its process, with `JAXE_RAY_GROUPS=count`.
    #[test]
    #[ignore = "requires a D3D12 device and JAXE_RAY_GROUPS=count"]
    fn a_set_is_found_through_the_titles_own_tables_and_counted() {
        assert!(crate::ray_groups::on(), "run it alone, with JAXE_RAY_GROUPS=count");
        let host = crate::host::host().expect("a device");
        const PROGRAMS: u32 = 4;
        const PLACES: u32 = 64;
        // Groups, starts, rows and counts, one behind the other on pages of their own.
        let memory = Box::leak(vec![0_u64; 5 << 13].into_boxed_slice()).as_ptr() as u64;
        let at = [0, 1, 2, 3].map(|n| memory.next_multiple_of(1 << 16) + (n << 16));
        let sizes = [32 * PROGRAMS, 4 * PLACES, 2 * PLACES * PROGRAMS, 4 * PLACES];
        for (n, (at, size)) in at.into_iter().zip(sizes).enumerate() {
            assert!(crate::regions::take(at as usize, size as usize));
            crate::shadow::register(1 + n, at, size.into());
        }
        let mut heap = descriptor::test_view_heap();
        let slots = Box::leak(Box::new([[0_u64; 4]; 32]));
        heap.start = slots.as_mut_ptr() as u64;
        // (As the title makes them: of memory it placed itself, a buffer by its length, the view raw.)
        let show = |slot: u64, n: usize| {
            let (mut buffer, mut view) = ([0_u32; 14], [0_u32; 16]);
            (buffer[0], buffer[4]) = (1, sizes[n]);
            (view[0], view[1], view[4], view[8]) = (39, 1, sizes[n] / 4, 1);
            (view[10], view[11]) = (at[n] as u32, (at[n] >> 32) as u32);
            descriptor::create_placed_uav(std::ptr::null(), &buffer, &view, heap.start + slot * 32);
        };
        // The sums' table begins at 0, the sorter's at 16.
        for (slot, n) in [(4, 0), (7, 1), (8, 2), (16 + 4, 1), (16 + 6, 3)] {
            show(slot, n);
        }
        // The second program: two rows of 20 groups, for place 5 with 640 rays and place 6 with three.
        let mut words = [[0_u32; 128]; 4];
        words[0][8..11].copy_from_slice(&[20, 2, 1]);
        words[2][32] = 5 | 6 << 16;
        words[3][5..7].copy_from_slice(&[640, 3]);
        let bytes = size_of_val(&words) as u64;
        let (from, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes).unwrap();
        // SAFETY: a mapping of that many bytes.
        unsafe { data.cast::<[[u32; 128]; 4]>().write(words) };
        let copies = at.map(|at| crate::shadow::find(at, 4).expect("a copy on the card"));
        let list = host.new_list().unwrap();
        for (n, (copy, size)) in copies.iter().zip(sizes).enumerate() {
            assert!(copy.owned());
            // SAFETY: an open list and live buffers.
            unsafe { list.list.CopyBufferRegion(&copy.buffer, copy.offset(at[n]), &from, 512 * n as u64, size.into()) };
        }
        crate::barriers::wait(&list, crate::barriers::Wait::CopyAfter);

        let mut state = State::default();
        let mut numbers = crate::draw::SmallWords::default();
        numbers.write_at(0, &[PROGRAMS, 32, 0, PLACES]);
        state.compute = vec![Root::None, Root::Table(heap.start), Root::Constants(numbers)];
        state.rays_behind("8dd8d739047fe557");
        state.compute = vec![Root::None, Root::Table(heap.start + 16 * 32), Root::None];
        state.rays_behind("52e4d3db5aca7758");
        let mut launch = |place: u64| crate::ray_groups::launch(&list, &mut state.rays, at[0] + 32 * place, "002f8eb4802deb36");
        assert!(launch(1), "the first launch of the set");
        assert!(!launch(2), "once");
        assert_eq!(state.rays.said, Some("ray hits: light probes"));
        // Another dispatch is not called so, and the list's end forgets the set.
        state.rays_behind("2dc364df5d3278b8");
        assert_eq!(state.rays.said, None);
        state.clear();
        assert!(!crate::ray_groups::launch(&list, &mut state.rays, at[0], "002f8eb4802deb36"));
        list.close();
        host.execute(&[&list]);
        // SAFETY: a plain query.
        unsafe { host.device.GetDeviceRemovedReason() }.unwrap();
        // Sets, launches, groups, those with rays, left once cut (nothing is known of the program yet), rows.
        assert_eq!(crate::ray_groups::told_of(3), [1, 1, 40, 21, 40, 2, 0, 0]);
    }
}
