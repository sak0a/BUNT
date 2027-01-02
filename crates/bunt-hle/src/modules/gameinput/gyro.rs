//! L2 motion assist for DualSense. Sensor positions and units follow
//! hid-playstation and Darner Native's Sony gyro. Keep the physical stick
//! usable, with no synthetic movement in menus or behind the wheel.
use super::PadState;
use std::sync::LazyLock;

static GAIN: LazyLock<f32> = LazyLock::new(|| {
    std::env::var("BUNT_DS_GYRO")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or_default()
        .clamp(0., 4.)
});

pub(crate) fn enabled() -> bool {
    *GAIN > 0.
}

fn word(bytes: &[u8], at: usize) -> f32 {
    f32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

pub(super) struct Motion {
    axes: [(f32, f32); 2],
    filtered: [f32; 2],
    last: Option<u32>,
}

impl Motion {
    /// Feature 05 is read before the pairing request reuses the buffer.
    pub(super) fn new(cal: &[u8]) -> Self {
        let mut axes = [(0., 2000. / 32768.); 2];
        if cal.len() >= 23 && cal[0] == 5 {
            for (i, axis) in axes.iter_mut().enumerate() {
                let bias = word(cal, 1 + 2 * i);
                let scale = (word(cal, 19) + word(cal, 21))
                    / (word(cal, 7 + 4 * i) - word(cal, 9 + 4 * i)).abs();
                if bias.abs() < 200. && (0.03..=0.12).contains(&scale) {
                    *axis = (bias, scale);
                }
            }
        }
        Self {
            axes,
            filtered: [0.; 2],
            last: None,
        }
    }

    pub(super) fn apply(&mut self, report: &[u8], wireless: bool, pad: &mut PadState) {
        let gain = if crate::mapmouse::aiming() { *GAIN } else { 0. };
        self.sample(report, wireless, pad, gain);
    }

    fn sample(&mut self, report: &[u8], wireless: bool, pad: &mut PadState, gain: f32) {
        let offset = usize::from(wireless);
        if gain <= 0.
            || pad.left_trigger < 0.25
            || report.len() < 32 + offset
            || report[0] != if wireless { 0x31 } else { 1 }
        {
            self.last = None;
            self.filtered = [0.; 2];
            return;
        }
        let bytes = &report[offset..];
        let time = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
        let Some(last) = self.last.replace(time) else {
            return;
        };
        let elapsed = time.wrapping_sub(last);
        if elapsed > 150_000 {
            self.filtered = [0.; 2];
            return;
        }
        // A 12 ms low pass, independent of USB/Bluetooth report frequency.
        let alpha = elapsed as f32 / (elapsed as f32 + 36_000.);
        for (i, (bias, scale)) in self.axes.iter().copied().enumerate() {
            let speed = (word(bytes, 16 + 2 * i) - bias) * scale;
            let turn = (speed.abs() - 1.5).max(0.) * speed.signum();
            self.filtered[i] += (turn - self.filtered[i]) * alpha;
        }
        let [pitch, yaw] = self.filtered;
        pad.right_x = (pad.right_x - yaw * gain / 150.).clamp(-1., 1.);
        pad.right_y = (pad.right_y + pitch * gain / 150.).clamp(-1., 1.);
    }
}

#[test]
fn calibrated_motion_requires_l2_and_valid_clock_on_both_links() {
    for wireless in [true, false] {
        let mut cal = [0; 23];
        cal[0] = 5;
        cal[1] = 100;
        cal[7..9].copy_from_slice(&10000i16.to_le_bytes());
        cal[9..11].copy_from_slice(&(-10000i16).to_le_bytes());
        cal[19..21].copy_from_slice(&1000i16.to_le_bytes());
        let mut gyro = Motion::new(&cal);
        let mut p = PadState {
            left_trigger: 1.,
            ..Default::default()
        };
        let mut bytes = [0; 33];
        let offset = usize::from(wireless);
        bytes[0] = if wireless { 0x31 } else { 1 };
        bytes[16 + offset] = 100;
        bytes[18 + offset..20 + offset].copy_from_slice(&(-2200i16).to_le_bytes());
        for stamp in [u32::MAX - 3000, 9000] {
            bytes[28 + offset..32 + offset].copy_from_slice(&stamp.to_le_bytes());
            gyro.sample(&bytes, wireless, &mut p, 1.);
        }
        assert!(p.right_x > 0.1);
        assert_eq!(p.right_y, 0.);
        p.right_x = 0.;
        p.left_trigger = 0.;
        gyro.sample(&bytes, wireless, &mut p, 1.);
        p.left_trigger = 1.;
        gyro.sample(&bytes[..10], wireless, &mut p, 1.);
        gyro.sample(&bytes, wireless, &mut p, 0.);
        assert_eq!(p.right_x, 0.);
    }
}
