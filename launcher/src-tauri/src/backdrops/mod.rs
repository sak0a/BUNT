//! The picture behind the window: photographs from the internet that are downloaded when the player picks one, and the
//! player's own. `schema/backgrounds.json` lists the photographs; the first of them comes with the launcher.

mod folder;
mod link;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Refusal, Reply, input, reply};
use crate::ctx::Ctx;
use crate::open;
use crate::text;
use crate::ui::{Done, Pick, Stop};
use folder::{Colors, Folder, Kept, Look, Own};

const SECONDS: u64 = 30;

#[derive(Deserialize)]
struct Photo {
    id: String,
    url: String,
    /// Where its photographer is named.
    page: String,
}

static PHOTOS: LazyLock<Vec<Photo>> = LazyLock::new(|| {
    #[derive(Deserialize)]
    struct List {
        pictures: Vec<Photo>,
    }
    let list: List = serde_json::from_str(include_str!("../../../schema/backgrounds.json"))
        .expect("schema/backgrounds.json is a list of pictures");
    list.pictures
});

/// The one the launcher has with it, so it needs no download.
fn bundled() -> &'static str {
    &PHOTOS[0].id
}

#[derive(Default)]
pub struct State {
    /// Held while the list of what is kept changes.
    lock: Mutex<()>,
    /// Counts the picks: a download that ends after the player picked something else changes nothing.
    asked: AtomicU64,
}

impl State {
    fn hold(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(&self) -> u64 {
        self.asked.fetch_add(1, Ordering::SeqCst) + 1
    }
}

/// What the window needs before it draws anything.
pub fn boot(ctx: &Arc<Ctx>) {
    let _lock = ctx.backdrops.hold();
    let folder = Folder::of(&ctx.install);
    show(ctx, &folder, &folder.kept().unwrap_or_default());
}

pub fn begin(_: &Arc<Ctx>) {}

pub fn refresh(_: &Arc<Ctx>) {}

/// The picture first: the window waits for it until the list names it as the one that is picked.
fn show(ctx: &Ctx, folder: &Folder, kept: &Kept) {
    let picture = folder.picture(&kept.picked);
    let picked = match picture {
        Some(_) => kept.picked.as_str(),
        // Its file is gone. The choice stays in the file for when it is back.
        None => bundled(),
    };
    ctx.fact(
        "backdrop",
        &picture.map(|picture| json!({ "id": picked, "picture": picture })),
    );
    let saved: Vec<_> = PHOTOS
        .iter()
        .filter(|photo| photo.id == bundled() || folder.has(&photo.id))
        .map(|photo| &photo.id)
        .collect();
    let own: Vec<_> = kept.own.iter().filter(|own| folder.has(&own.id)).collect();
    ctx.fact(
        "backdrops",
        &json!({
            "picked": picked,
            "colors": kept.colors,
            "glass": kept.glass,
            "blur": kept.blur,
            "brightness": kept.brightness,
            "saved": saved,
            "own": own,
        }),
    );
}

fn change(ctx: &Ctx, act: impl FnOnce(&Folder, &mut Kept) -> Done) -> Done {
    let _lock = ctx.backdrops.hold();
    let folder = Folder::of(&ctx.install);
    let mut kept = folder.kept()?;
    act(&folder, &mut kept)?;
    folder.keep(&kept)?;
    show(ctx, &folder, &kept);
    Ok(())
}

/// Shows a picture, and downloads it the first time.
fn pick(ctx: &Ctx, id: &str) -> Done {
    let asked = ctx.backdrops.ask();
    let folder = Folder::of(&ctx.install);
    if id != bundled() && !folder.has(id) {
        let photo = PHOTOS.iter().find(|photo| photo.id == id);
        let photo = photo.ok_or_else(|| text!("backdrops.gone"))?;
        let bytes = link::download(&photo.url)?;
        folder.add(id, &bytes)?;
    }
    if ctx.backdrops.asked.load(Ordering::SeqCst) != asked {
        // Only that it is there now.
        return change(ctx, |_, _| Ok(()));
    }
    change(ctx, |_, kept| {
        kept.picked = id.to_owned();
        Ok(())
    })
}

/// Takes over a picture of the player's and shows it. The same one again is only picked.
fn add(ctx: &Ctx, name: &str, bytes: &[u8]) -> Done<String> {
    ctx.backdrops.ask();
    let id = folder::id_of(bytes);
    change(ctx, |folder, kept| {
        if !kept.own.iter().any(|own| own.id == id) {
            if kept.own.len() >= folder::MOST {
                return Err(text!("backdrops.full", &folder::MOST).into());
            }
            kept.own.push(Own {
                id: id.clone(),
                name: folder::tidy(name),
                look: None,
            });
        }
        folder.add(&id, bytes)?;
        kept.picked.clone_from(&id);
        Ok(())
    })?;
    Ok(id)
}

/// Asks for a file. `None` when the player picks none.
fn add_file(ctx: &Ctx) -> Done<Option<String>> {
    let asked = Pick {
        title: Some(text!("backdrops.file")),
        filter: Some(("PNG, JPEG, WebP", &["png", "jpg", "jpeg", "webp"])),
        ..Pick::default()
    };
    let Some(path) = ctx.pick(asked) else {
        return Ok(None);
    };
    let bytes = folder::read(&path)?;
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    add(ctx, &name, &bytes).map(Some)
}

#[derive(Deserialize)]
struct Id {
    id: String,
}

#[derive(Deserialize)]
struct Link {
    url: String,
}

#[derive(Deserialize)]
struct Set {
    colors: Option<Colors>,
    glass: Option<u8>,
    blur: Option<u8>,
    brightness: Option<u8>,
}

#[derive(Deserialize)]
struct Describe {
    id: String,
    look: Look,
}

pub fn action(ctx: &Arc<Ctx>, name: &str, value: Value) -> Reply {
    match name {
        "pick" => reply(pick(ctx, &input::<Id>(value)?.id)?),
        "file" => reply(add_file(ctx)?),
        "link" => {
            let (name, bytes) = link::fetch(input::<Link>(value)?.url.trim())?;
            reply(add(ctx, &name, &bytes)?)
        }
        "set" => {
            let set: Set = input(value)?;
            reply(change(ctx, |_, kept| {
                kept.colors = set.colors.or(kept.colors);
                kept.glass = set.glass.unwrap_or(kept.glass);
                kept.blur = set.blur.unwrap_or(kept.blur);
                kept.brightness = set.brightness.unwrap_or(kept.brightness);
                Ok(())
            })?)
        }
        // Back to how the launcher looks by itself. The pictures stay.
        "reset" => {
            ctx.backdrops.ask();
            reply(change(ctx, |_, kept| {
                let own = std::mem::take(&mut kept.own);
                *kept = Kept {
                    own,
                    ..Kept::default()
                };
                Ok(())
            })?)
        }
        // The window can draw, so it makes the small picture and finds the colours of a new one.
        "describe" => {
            let Describe { id, look } = input(value)?;
            if !look.is_good() {
                return Err(Refusal::Unknown);
            }
            reply(change(ctx, |_, kept| {
                if let Some(own) = kept.own.iter_mut().find(|own| own.id == id) {
                    own.look = Some(look);
                }
                Ok(())
            })?)
        }
        "page" => {
            let Id { id } = input(value)?;
            let photo = PHOTOS.iter().find(|photo| photo.id == id);
            let photo = photo.ok_or(Refusal::Unknown)?;
            open::browse(&photo.page)
                .map_err(|_| Refusal::from(Stop::from(text!("app.openFailed"))))?;
            reply(())
        }
        "remove" => {
            let Id { id } = input(value)?;
            reply(change(ctx, |folder, kept| {
                if !kept.own.iter().any(|own| own.id == id) {
                    return Err(text!("backdrops.gone").into());
                }
                folder.remove(&id)?;
                kept.own.retain(|own| own.id != id);
                if kept.picked == id {
                    bundled().clone_into(&mut kept.picked);
                }
                Ok(())
            })?)
        }
        _ => Err(Refusal::Unknown),
    }
}
