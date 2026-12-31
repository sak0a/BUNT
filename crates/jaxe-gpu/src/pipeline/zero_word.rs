//! The way back for a graphics pipeline that has no room for the zero word of NVIDIA cards.
//!
//! With `jaxe_shader::native::nvidia::USER_ZERO` a graphics program has one dword more among its
//! user data, and those come in fours: a program whose last four were full takes four more of the
//! 64 dwords a D3D12 root signature has. By the figures of other projects the largest pair of the
//! title's stays at 60. One that passed 64 would be refused and what it draws would be missing.
//! Its programs are made without the word instead, counted and said once: first the vertex or mesh
//! program alone, as only pixel programs were seen to read old words, then the pixel program too.

use std::sync::{Arc, OnceLock};

use jaxe_shader::RootType;
use jaxe_shader::native::nvidia::ZERO_WORD;
use windows::Win32::Graphics::Direct3D12::*;

use super::{Shader, Translated};

/// The dwords of a root signature.
const MOST: u32 = 64;

/// The dwords `params` take.
fn taken(params: &[D3D12_ROOT_PARAMETER1]) -> u32 {
    let of = |p: &D3D12_ROOT_PARAMETER1| match p.ParameterType {
        D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE => 1,
        // SAFETY: the union holds what the type says.
        D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS => unsafe { p.Anonymous.Constants.Num32BitValues },
        _ => 2,
    };
    params.iter().map(of).sum()
}

/// The dwords `host` takes less without the zero word.
fn saved(host: &jaxe_shader::emit::HostShader) -> u32 {
    let zero = RootType::Other(ZERO_WORD);
    if host.user_data.iter().all(|u| u.root != zero) {
        return 0;
    }
    let others = host.user_data.iter().filter(|u| u.root != zero);
    host.user_data_dwords() - others.map(|u| u.index + 1).max().unwrap_or(0).next_multiple_of(4)
}

/// Which programs go without the word for a signature of `all` dwords to fit, by what each saves,
/// the pixel program last. `None` where it fits as it is, or not even so.
fn go_without(all: u32, saves: &[u32]) -> Option<Vec<bool>> {
    let mut over = all.checked_sub(MOST).filter(|&over| over > 0)?;
    let without = saves.iter().map(|&saves| {
        let goes = over > 0 && saves > 0;
        over = if goes { over.saturating_sub(saves) } else { over };
        goes
    });
    let without: Vec<_> = without.collect();
    (over == 0).then_some(without)
}

/// The programs to make a pipeline of `stages` (its programs, the pixel program last) with in
/// place of `shaders`, if the root signature `params` does not fit and does without the word.
pub(super) fn instead(
    shaders: &[Arc<Shader>],
    stages: &[(&Arc<Shader>, &Translated)],
    params: &[D3D12_ROOT_PARAMETER1],
) -> Option<Vec<Arc<Shader>>> {
    let all = taken(params);
    let saves: Vec<_> = stages.iter().map(|(_, t)| saved(&t.host)).collect();
    let without = go_without(all, &saves)?;
    let goes = |s: &Arc<Shader>| {
        stages.iter().zip(&without).any(|((stage, _), &goes)| goes && Arc::ptr_eq(stage, s))
    };
    crate::shortcuts::count(crate::shortcuts::Cut::ZeroWord);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        let programs: Vec<_> = shaders.iter().filter(|s| goes(s)).collect();
        tracing::warn!(
            all,
            ?programs,
            "NVIDIA: no room for the zero word in a root signature; these programs go without it and may read an older \
             draw's values (JAXE_NVIDIA_USER_ZERO; said once, counted as zero_words_left_out)"
        );
    });
    Some(shaders.iter().map(|s| if goes(s) { s.without_zero() } else { s.clone() }).collect())
}

impl Shader {
    /// The same program, translated without the zero word: one of its own, made once.
    fn without_zero(&self) -> Arc<Shader> {
        let plain = self.plain.get_or_init(|| {
            Arc::new(Shader {
                opposite_focus: self.opposite_focus,
                cull: self.cull,
                reflection: self.reflection,
                stage: self.stage,
                hash: self.hash.clone(),
                container: self.container.clone(),
                phone: self.phone,
                ray_miss: self.ray_miss,
                translated: OnceLock::new(),
                quad: OnceLock::new(),
                no_zero: true,
                plain: OnceLock::new(),
            })
        });
        plain.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jaxe_shader::emit::{HostShader, UserData};

    /// A program's translation that asks for `words` of user data and no more.
    fn host(words: &[(u32, RootType)]) -> HostShader {
        HostShader {
            stage: jaxe_shader::HwStage::Ps,
            dxil: Vec::new(),
            user_data: words.iter().map(|&(index, root)| UserData { index, slot: 0, root, dword: 0 }).collect(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            mesh_emu: None,
            slot_views: Vec::new(),
        }
    }

    fn program(stage: &'static str, words: &[(u32, RootType)]) -> Arc<Shader> {
        let shader = Shader {
            opposite_focus: false,
            cull: false,
            reflection: None,
            stage,
            hash: stage.to_owned(),
            container: vec![1, 2, 3],
            phone: None,
            ray_miss: false,
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            no_zero: false,
            plain: OnceLock::new(),
        };
        let translated = super::super::native_half(host(words), Vec::new());
        assert!(shader.translated.set(Some(translated)).is_ok());
        Arc::new(shader)
    }

    /// Root constants of the stages, and `views` root views.
    fn params(stages: &[&Arc<Shader>], views: usize) -> Vec<D3D12_ROOT_PARAMETER1> {
        let constants = |s: &&Arc<Shader>| D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    Num32BitValues: s.translated().unwrap().host.user_data_dwords(),
                    ..Default::default()
                },
            },
            ..Default::default()
        };
        let of = |kind| D3D12_ROOT_PARAMETER1 { ParameterType: kind, ..Default::default() };
        let mut params: Vec<_> = stages.iter().map(constants).collect();
        params.extend((0..views).map(|_| of(D3D12_ROOT_PARAMETER_TYPE_SRV)));
        params.push(of(D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE));
        params
    }

    #[test]
    fn a_pipeline_past_64_dwords_goes_without_the_zero_word_and_is_counted() {
        let (zero, title) = (RootType::Other(ZERO_WORD), RootType::Constants);
        // Sixteen words of the title's each: the zero begins a row, 20 dwords.
        let mesh = program("mesh", &[(15, title), (16, zero)]);
        let pixel = program("pixel", &[(3, title), (15, title), (16, zero)]);
        let shaders = [mesh.clone(), pixel.clone()];
        let ask = |views| {
            let stages = [&mesh, &pixel].map(|s| (s, s.translated().unwrap()));
            instead(&shaders, &stages, &params(&[&mesh, &pixel], views))
        };
        let count = || crate::shortcuts::counted(crate::shortcuts::Cut::ZeroWord);
        let before = count();
        // 20 + 20 + 1 and two for each view: 63 with eleven. Nothing changes where all fits.
        assert!(ask(11).is_none());
        assert_eq!(count(), before);
        // 65 and 67: enough without the mesh program's. 69 and 71: both go.
        for (views, goes) in [(12, [true, false]), (13, [true, false]), (14, [true, true]), (15, [true, true])] {
            let made = ask(views).unwrap_or_else(|| panic!("{views} views: the pipeline is refused"));
            let same = [0, 1].map(|i| !Arc::ptr_eq(&made[i], &shaders[i]));
            assert_eq!(same, goes, "{views} views");
            for (made, was) in made.iter().zip(&shaders).filter(|(made, _)| made.no_zero) {
                assert_eq!((made.stage, &made.hash, &made.container), (was.stage, &was.hash, &was.container));
                assert!(made.translated.get().is_none(), "its translation is the one with the word");
            }
            // Made once for all its pipelines.
            assert!(Arc::ptr_eq(&made[0], &ask(views).unwrap()[0]));
        }
        assert_eq!(count(), before + 8);
        // 73 do not fit without either: refused, as it would be without the mend.
        assert!(ask(16).is_none());
    }

    /// With the sharper textures the road's concrete has a sampler of its own, named in the
    /// program's last free dword, on NVIDIA too: the zero lies behind it
    /// (`nvidia::ROAD_DWORD`).
    #[test]
    fn the_road_has_its_own_sampler_beside_the_zero_word() {
        use crate::sampler::ROAD_WORD;
        use jaxe_shader::native::nvidia::ROAD_DWORD;
        if crate::host::test_card::apart_with(&[("JAXE_UPSCALER_BIAS", "1")]) {
            return;
        }
        let (zero, title) = (RootType::Other(ZERO_WORD), RootType::Constants);
        let bound = |hash, words: &[_]| {
            let mut host = host(words);
            super::super::road_sampler_binding(hash, &mut host);
            host.user_data.iter().find(|u| u.root == RootType::Other(ROAD_WORD)).map(|u| u.index)
        };
        const ROAD: &str = "d4f7cbbbf181e452";
        assert_eq!(bound(ROAD, &[(8, title), (10, title)]), Some(ROAD_DWORD));
        assert_eq!(bound(ROAD, &[(8, title), (10, title), (12, zero)]), Some(ROAD_DWORD));
        assert_eq!(bound(ROAD, &[(8, title), (9, title), (10, zero)]), Some(ROAD_DWORD));
        // Control: where the zero took that place the road went without, and no other program has one.
        assert_eq!(bound(ROAD, &[(8, title), (10, title), (11, zero)]), None);
        assert_eq!(bound("a09dcf112c9345a7", &[(8, title), (10, title), (12, zero)]), None);
    }

    /// A word behind others in a row that is begun costs nothing, and none is no reason to try.
    #[test]
    fn only_a_word_that_takes_a_row_of_its_own_can_be_saved() {
        let (zero, title) = (RootType::Other(ZERO_WORD), RootType::Constants);
        for (words, saves) in [
            (&[(9, title), (10, zero)][..], 0),
            (&[(11, title), (12, zero)], 4),
            (&[(10, title), (11, RootType::Other(crate::sampler::ROAD_WORD)), (12, zero)], 4),
            (&[(15, title)], 0),
            (&[], 0),
        ] {
            assert_eq!(saved(&program("pixel", words).translated().unwrap().host), saves, "{words:?}");
        }
        assert_eq!(go_without(65, &[0, 0]), None);
        assert_eq!(go_without(65, &[0, 4]), Some(vec![false, true]));
    }
}
