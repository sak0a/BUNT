//! A draw as the full card times count it (`crate::cardzones::counting`): under its pipeline's
//! programs, by the depth planes it uses, and what it does to a target the title cleared.

use super::State;
use crate::cardzones::kinds::{Next, Planes};
use crate::cardzones::{Kind, pipeline, told};
use crate::descriptor::RtvRecord;
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;
use windows::Win32::Graphics::Direct3D12::D3D12_DSV_FLAG_NONE;
use windows::core::Interface;

impl State {
    /// Whether the title has `view` bound as a target.
    pub(crate) fn binds(&self, view: &RtvRecord) -> bool {
        self.depth_view.as_ref() == Some(view) || self.target_views.contains(view)
    }

    /// The mark of a draw with `p` into the bound targets, before it is recorded.
    pub(super) fn draw_told(&self, list: &HostList, p: &HostPipeline) {
        let planes = if self.depth == 0 {
            Planes::Neither
        } else {
            let view = self.depth_view.as_ref().and_then(RtvRecord::depth_desc);
            p.outputs.planes(view.map_or(D3D12_DSV_FLAG_NONE, |v| v.Flags))
        };
        told(list, pipeline(p), p.pso.as_raw() as u64, Kind::Draw(planes), 0);
        let triangle = list.zones.is_triangle();
        list.zones.cleared.used(|resource, _, cleared| {
            let target = self.target_views.iter().position(|v| v.resource as usize == resource);
            if target.is_none() && self.depth != resource {
                return None;
            }
            if !triangle || !self.in_view(cleared.width, cleared.height) {
                return Some(Next::Draws);
            }
            let over = target.is_some_and(|i| i < 8 && p.outputs.replaces & 1 << i != 0)
                && !(self.depth != 0 && p.outputs.can_fail());
            Some(if over { Next::Over } else { Next::Onto })
        });
    }

    /// Whether the first viewport and scissor leave all of a target of this size in view.
    fn in_view(&self, width: u32, height: u32) -> bool {
        let (Some(v), Some(r)) = (self.viewports.first(), self.scissors.first()) else {
            return false;
        };
        let (w, h) = (width as f32, height as f32);
        v.TopLeftX <= 0.0
            && v.TopLeftY <= 0.0
            && v.TopLeftX + v.Width >= w
            && v.TopLeftY + v.Height >= h
            && r.left <= 0
            && r.top <= 0
            && i64::from(r.right) >= i64::from(width)
            && i64::from(r.bottom) >= i64::from(height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cardzones::kinds::{Cleared, Outputs, tests::output};
    use crate::cardzones::{marks_of, title_told};
    use crate::host::{stand_in, test_card};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT;

    const SCREEN: Cleared =
        Cleared { planes: 0, format: 26, width: 64, height: 32, layers: 1, bound: true, part: false };

    fn view(resource: usize) -> RtvRecord {
        // Tagged, not described, and its resource.
        RtvRecord::from_words([u64::from(u32::from_le_bytes(*b"vRTV")), resource as u64, 0, 0, 0]).unwrap()
    }

    fn state(target: usize, depth: usize) -> State {
        let mut state = State::default();
        state.target_views.push(view(target));
        state.depth = depth;
        state.viewports.push(D3D12_VIEWPORT { Width: 64.0, Height: 32.0, MaxDepth: 1.0, ..Default::default() });
        state.scissors.push(RECT { left: 0, top: 0, right: 64, bottom: 32 });
        state
    }

    #[test]
    fn a_draw_is_told_by_its_planes_and_what_it_does_to_a_cleared_target() {
        if test_card::apart_with(&[("BUNT_CARD_TIMES", "1")]) {
            return;
        }
        let list = stand_in::install().new_list().unwrap();
        let (marks, over, blends) = (output(true, true), output(false, true), output(false, false));
        let pipelines = [marks, over, blends].map(HostPipeline::for_test);
        let [marks, over, blends] = &pipelines;
        let next = |draw: &mut State, p: &HostPipeline, triangle: bool| {
            title_told(&list, "a clear", Kind::Clear(SCREEN), 1);
            list.zones.cleared.cleared(7, 70, SCREEN);
            list.zones.triangle(triangle);
            // As every draw comes to it.
            assert!(draw.bind(&list, p, false));
            list.zones.triangle(false);
            let waits = list.zones.cleared.any();
            list.zones.cleared.over();
            let said = crate::cardzones::kinds::taken_so_far(&SCREEN);
            crate::cardzones::kinds::said();
            (waits, said)
        };
        let mut screen = state(7, 0);
        assert!(screen.binds(&view(7)) && !screen.binds(&view(8)));
        assert_eq!(next(&mut screen, over, true), (false, vec![Next::Over]));
        assert_eq!(next(&mut screen, blends, true), (false, vec![Next::Onto]));
        assert_eq!(next(&mut screen, over, false), (false, vec![Next::Draws]));
        // Into another target: the cleared one waits on, and the list ends.
        assert_eq!(next(&mut state(8, 0), over, true), (true, vec![Next::Nothing]));
        // A test that can fail, where there is a depth texture.
        assert_eq!(next(&mut state(7, 9), marks, true), (false, vec![Next::Onto]));
        assert_eq!(next(&mut screen, marks, true), (false, vec![Next::Over]));
        // As a depth texture itself, and with half of it in view.
        assert_eq!(next(&mut state(8, 7), over, true), (false, vec![Next::Onto]));
        let mut half = state(7, 0);
        half.scissors[0].right = 32;
        assert_eq!(next(&mut half, over, true), (false, vec![Next::Draws]));

        // Two draws in a row are one mark of two calls; the planes are used with a depth texture alone.
        let before = marks_of(&list).len();
        for draw in [&mut state(7, 9), &mut state(7, 9), &mut screen] {
            assert!(draw.bind(&list, marks, false));
        }
        let told: Vec<_> = marks_of(&list)[before..].iter().map(|m| (m.1, m.2)).collect();
        assert_eq!(told, [(Some(Kind::Draw(Planes::BothWritten)), 2), (Some(Kind::Draw(Planes::Neither)), 1)]);
        assert_ne!(Outputs::default(), marks.outputs);
    }
}
