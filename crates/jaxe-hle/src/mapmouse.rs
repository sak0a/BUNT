//! Hand off touch gestures from HID to the validated camera callback. The reader
//! never follows game pointers. A mode change discards any unconsumed movement.
use crate::modules::gameinput::MapDragStep;
use std::sync::{
    Mutex,
    atomic::{AtomicU8, Ordering},
};

const GAME: u8 = 1;
const MAP: u8 = 2;
const AIM: u8 = 4;
static CONTEXT: AtomicU8 = AtomicU8::new(0);
static PENDING: Mutex<Movement> = Mutex::new(Movement {
    pan: [0.; 2],
    zoom: 0,
});

fn context(focused: bool, map: bool, menu: bool, on_foot: bool) -> u8 {
    if !focused {
        0
    } else if map {
        MAP
    } else if menu {
        0
    } else if on_foot {
        GAME | AIM
    } else {
        GAME
    }
}

pub(crate) fn update(focused: bool, map: bool, menu: bool, on_foot: bool) {
    let next = context(focused, map, menu, on_foot);
    if CONTEXT.swap(next, Ordering::Relaxed) == MAP && next != MAP {
        clear();
    }
}

pub fn is_map_active() -> bool {
    CONTEXT.load(Ordering::Relaxed) == MAP
}
pub(crate) fn blocked() -> bool {
    CONTEXT.load(Ordering::Relaxed) == 0
}
pub(crate) fn aiming() -> bool {
    CONTEXT.load(Ordering::Relaxed) & AIM != 0
}

#[derive(Default)]
struct Movement {
    pan: [f32; 2],
    zoom: i32,
}

impl Movement {
    fn add(&mut self, pan: [f32; 2], zoom: i32) {
        if pan.iter().all(|n| n.is_finite()) {
            for (sum, delta) in self.pan.iter_mut().zip(pan) {
                *sum = (*sum + delta).clamp(-0.7, 0.7);
            }
        }
        self.zoom = self.zoom.saturating_add(zoom).clamp(-1440, 1440);
    }

    fn take(&mut self) -> (Option<MapDragStep>, i32) {
        let Self { pan: [x, y], zoom } = std::mem::take(self);
        let drag = (x != 0. || y != 0.).then(|| MapDragStep {
            prev_norm: [0.5 - x / 2., 0.5 - y / 2.],
            cur_norm: [0.5 + x / 2., 0.5 + y / 2.],
            dx_px: (1920. * x).round() as i32,
            dy_px: (1080. * y).round() as i32,
        });
        (drag, zoom)
    }
}

pub(crate) fn queue(pan: [f32; 2], zoom: i32) {
    if pan != [0.; 2] || zoom != 0 {
        let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if is_map_active() {
            pending.add(pan, zoom);
        }
    }
}

pub(crate) fn clear() {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Movement::default();
}

pub(crate) fn take() -> (Option<MapDragStep>, i32) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[test]
fn motion_is_combined_bounded_and_consumed_once() {
    let mut m = Movement::default();
    m.add([0.125, -0.25], 120);
    m.add([0.125, 0.], 120);
    m.add([f32::NAN, 1.], 0);
    let (drag, zoom) = m.take();
    let drag = drag.unwrap();
    assert_eq!((drag.dx_px, drag.dy_px, zoom), (480, -270, 240));
    assert_eq!(m.take(), (None, 0));
    m.add([5., -5.], i32::MAX);
    assert_eq!(m.take().1, 1440);
}

#[test]
fn map_and_menu_gate_swipes_and_motion() {
    assert_eq!(context(true, true, true, true), MAP);
    assert_eq!(context(true, false, true, true), 0);
    assert_eq!(context(false, true, false, true), 0);
    assert_eq!(context(true, false, false, false), GAME);
    assert_eq!(context(true, false, false, true), GAME | AIM);
}
