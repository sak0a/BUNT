//! What the card's driver answers to a few questions of Direct3D 12 that this
//! layer has a use for and does not use yet, said once at the start.
//!
//! One line, `card answers`: a run's log then tells what may be built for that
//! driver, without a build made for asking. The questions are Microsoft's
//! (`d3d12.h` of the Agility SDK 1.621, `D3D12_FEATURE`), each a call that
//! reads what the driver said when the device was made. One that the runtime or
//! the driver is too old for is refused, which is told from a no.

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{D3D12_FEATURE, ID3D12Device};

const FENCE_BARRIERS: D3D12_FEATURE = D3D12_FEATURE(59);
const ASYNC_COMMANDS: D3D12_FEATURE = D3D12_FEATURE(63);
const OPTIONS22: D3D12_FEATURE = D3D12_FEATURE(65);
const DUMP_FILE: D3D12_FEATURE = D3D12_FEATURE(71);
const EXPLICIT_PSDBS: D3D12_FEATURE = D3D12_FEATURE(79);
const UAV_OF_DEPTH_STENCIL: D3D12_FEATURE = D3D12_FEATURE(81);

/// The answers, each as its structure's words. `None`: refused.
#[derive(Debug, Default, PartialEq, Eq)]
struct Answers {
    /// ShaderExecutionReorderingActuallyReorders, CreateByteOffsetViewsSupported,
    /// Max1DDispatchSize, Max1DDispatchMeshSize.
    options22: Option<[u32; 4]>,
    /// ExplicitPsdbsSupported.
    databases: Option<[u32; 1]>,
    /// UAVOfDepthStencilSupported, D32S8Interleaved.
    depth: Option<[u32; 2]>,
    /// D3D12_ASYNC_COMMANDS_IMPL.
    copies: Option<[u32; 1]>,
    /// SupportedByOS, DumpFileDriverTier, DumpFileDriverOptionsMask.
    dumps: Option<[u32; 3]>,
    /// NodeIndex and CommandListType (asked for: the first, direct),
    /// FenceBarriersTier, SupportFlags.
    fences: Option<[u32; 4]>,
}

impl Answers {
    /// Asks through `check`, which fills the words and says whether it could.
    fn of(mut check: impl FnMut(D3D12_FEATURE, &mut [u32]) -> bool) -> Self {
        fn one<const N: usize>(
            check: &mut impl FnMut(D3D12_FEATURE, &mut [u32]) -> bool,
            feature: D3D12_FEATURE,
        ) -> Option<[u32; N]> {
            let mut words = [0; N];
            check(feature, &mut words).then_some(words)
        }
        Self {
            options22: one(&mut check, OPTIONS22),
            databases: one(&mut check, EXPLICIT_PSDBS),
            depth: one(&mut check, UAV_OF_DEPTH_STENCIL),
            copies: one(&mut check, ASYNC_COMMANDS),
            dumps: one(&mut check, DUMP_FILE),
            fences: one(&mut check, FENCE_BARRIERS),
        }
    }

    fn text(&self) -> String {
        const REFUSED: &str = "not answered";
        let yes = |on: u32| if on != 0 { "yes" } else { "no" };
        let or_refused = |text: Option<String>| text.unwrap_or_else(|| REFUSED.to_owned());
        [
            format!(
                "groups in x of one dispatch: {}",
                or_refused(
                    self.options22
                        .map(|[_, _, groups, mesh]| format!("{groups}, of a mesh dispatch {mesh}"))
                )
            ),
            format!(
                "rays sorted by the card: {}",
                or_refused(self.options22.map(|[sorts, ..]| yes(sorts).to_owned()))
            ),
            format!(
                "shader databases of our own: {}",
                or_refused(self.databases.map(|[on]| yes(on).to_owned()))
            ),
            format!(
                "shaders write depth: {}",
                or_refused(self.depth.map(|[on, joined]| {
                    let how = if joined != 0 { ", with the stencil in one view" } else { "" };
                    format!("{}{how}", yes(on))
                }))
            ),
            format!(
                "copies in one call: {}",
                or_refused(self.copies.map(|[how]| {
                    match how {
                        0 => "no".to_owned(),
                        1 => "one after another, by the runtime".to_owned(),
                        2 => "yes, by the driver".to_owned(),
                        other => format!("{other}"),
                    }
                }))
            ),
            format!(
                "dump files: {}",
                or_refused(self.dumps.map(|[windows, tier, options]| {
                    format!("Windows {}, driver tier {tier}, options {options:#x}", yes(windows))
                }))
            ),
            format!(
                "fences inside a list: {}",
                or_refused(self.fences.map(|[.., tier, _]| format!("tier {tier}")))
            ),
        ]
        .join("; ")
    }
}

/// Asks `device` and says its answers. Once, where the host device is made.
pub(crate) fn ask(device: &ID3D12Device, vendor: u32, device_id: u32) {
    static ASKED: OnceLock<()> = OnceLock::new();
    if ASKED.set(()).is_err() {
        return;
    }
    let answers = Answers::of(|feature, words| {
        // SAFETY: a live device; it writes `words` of the given size.
        unsafe {
            device
                .CheckFeatureSupport(feature, words.as_mut_ptr().cast(), size_of_val(words) as u32)
        }
        .is_ok()
    });
    tracing::info!(
        card = format_args!("{vendor:04x}:{device_id:04x}"),
        "card answers: {}",
        answers.text()
    );
}

#[cfg(test)]
mod tests;
