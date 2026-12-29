//! `%LOCALAPPDATA%\jaxe\backgrounds`: the pictures, and what the player chose. Every install shares it.

use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::files::{is_invisible, patiently, write_whole};
use crate::install::Install;
use crate::text;
use crate::themes::{LARGEST_IMAGE, Picture, image, image_problem, is_color};
use crate::ui::Done;

/// Pictures of the player's own.
pub const MOST: usize = 60;
const LONGEST_NAME: usize = 60;
/// Characters of a small picture.
const LARGEST_THUMB: usize = 96 << 10;
const KEPT: &str = "backgrounds.json";
const KINDS: [&str; 3] = ["jpeg", "png", "webp"];

/// Where the window's colours come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Colors {
    Picture,
    Theme,
}

/// What the window found in a picture: `src/theme/palette.ts`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tones {
    accent: String,
    accent2: String,
    base: String,
    peak: f64,
    spark: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    thumb: String,
    tones: Tones,
}

impl Look {
    pub fn is_good(&self) -> bool {
        let Tones {
            accent,
            accent2,
            base,
            peak,
            spark,
        } = &self.tones;
        self.thumb.len() <= LARGEST_THUMB
            && image_problem(&self.thumb).is_none()
            && [accent, accent2, base].into_iter().all(|c| is_color(c))
            && [peak, spark].into_iter().all(|n| (0.0..=1.0).contains(n))
    }
}

/// A picture of the player's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Own {
    pub id: String,
    pub name: String,
    /// Not there until the window has seen it.
    #[serde(default)]
    pub look: Option<Look>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub picked: String,
    /// `None` until the player chooses: from the picture, unless they have picked a theme.
    pub colors: Option<Colors>,
    /// Each 0 to 100: how frosted the glass is, how soft the picture, and how bright.
    pub glass: u8,
    pub blur: u8,
    pub brightness: u8,
    pub own: Vec<Own>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            picked: super::bundled().to_owned(),
            colors: None,
            glass: 25,
            blur: 0,
            brightness: 100,
            own: vec![],
        }
    }
}

/// The name of a picture's file, by what is in it: nothing of the player's or of a link's gets into a path.
pub fn id_of(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    let short: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("own-{short}")
}

pub fn tidy(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .take(LONGEST_NAME)
        .collect();
    name.trim().to_owned()
}

/// The picture as an address the window can show, or why it cannot be a background.
fn address(bytes: &[u8]) -> Done<String> {
    match image(bytes) {
        Ok(address) if !address.starts_with("data:image/gif") => Ok(address),
        Err(Picture::Large) => Err(text!("backdrops.large", &(LARGEST_IMAGE >> 20)).into()),
        _ => Err(text!("backdrops.other").into()),
    }
}

/// A file the player picked. Never more of it than a picture may have.
pub fn read(path: &Path) -> Done<Vec<u8>> {
    let mut bytes = vec![];
    let file = patiently(|| fs::File::open(path))?;
    file.take(LARGEST_IMAGE as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub struct Folder(PathBuf);

impl Folder {
    pub fn of(install: &Install) -> Self {
        Self(install.shared().join("backgrounds"))
    }

    /// What the player chose. The defaults for a file that is missing or broken, an error for one that cannot be read
    /// now: writing the defaults over it would lose the player's list.
    pub fn kept(&self) -> io::Result<Kept> {
        let text = match patiently(|| fs::read(self.0.join(KEPT))) {
            Err(e) if e.kind() == ErrorKind::NotFound => vec![],
            read => read?,
        };
        let mut kept: Kept = serde_json::from_slice(&text).unwrap_or_default();
        kept.own.truncate(MOST);
        kept.own.retain(|own| is_own(&own.id));
        for own in &mut kept.own {
            own.look = own.look.take().filter(Look::is_good);
        }
        for part in [&mut kept.glass, &mut kept.blur, &mut kept.brightness] {
            *part = (*part).min(100);
        }
        Ok(kept)
    }

    pub fn keep(&self, kept: &Kept) -> Done {
        let mut kept = kept.clone();
        for part in [&mut kept.glass, &mut kept.blur, &mut kept.brightness] {
            *part = (*part).min(100);
        }
        let text = serde_json::to_vec_pretty(&kept).expect("choices are plain data");
        Ok(write_whole(&self.0.join(KEPT), &text)?)
    }

    fn file(&self, id: &str) -> Option<PathBuf> {
        if !is_own(id) && !super::PHOTOS.iter().any(|photo| photo.id == id) {
            return None;
        }
        KINDS
            .iter()
            .map(|kind| self.0.join(format!("{id}.{kind}")))
            .find(|path| path.is_file())
    }

    pub fn has(&self, id: &str) -> bool {
        self.file(id).is_some()
    }

    /// `None` when there is no such picture, or it is none any more.
    pub fn picture(&self, id: &str) -> Option<String> {
        address(&read(&self.file(id)?).ok()?).ok()
    }

    pub fn add(&self, id: &str, bytes: &[u8]) -> Done {
        let address = address(bytes)?;
        let kind = KINDS
            .into_iter()
            .find(|kind| address.starts_with(&format!("data:image/{kind};")))
            .ok_or_else(|| text!("backdrops.other"))?;
        Ok(write_whole(&self.0.join(format!("{id}.{kind}")), bytes)?)
    }

    pub fn remove(&self, id: &str) -> Done {
        while let Some(path) = self.file(id) {
            match patiently(|| fs::remove_file(&path)) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        Ok(())
    }
}

fn is_own(id: &str) -> bool {
    let code = id.strip_prefix("own-").unwrap_or_default();
    code.len() == 16 && code.bytes().all(|b| b.is_ascii_hexdigit())
}
