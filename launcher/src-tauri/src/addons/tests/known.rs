//! Add-ons and mods on made-up folders and a made-up network: what is answered, told and left is in
//! `tests/known/addons.txt`, written while the PowerShell launcher's own functions did the same with the same.

mod mods;
mod vise;

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::super::base::Base;
use super::super::{
    catalog, delete, kerosene, old, order, place, radio, sixm, vise_files, vise_menu,
};
use super::{Files, Pages, Place, age, content, settings, tree};
use crate::pairs::Pairs;
use crate::testing;
use crate::text;
use crate::text::Text;
use crate::ui::{Done, Kind, Script, Stop, Ui};

const API: &str = "https://api.github.com/repos";

struct Case {
    name: &'static str,
    call: &'static str,
    files: Vec<(&'static str, &'static str)>,
    /// Files that were written just now.
    fresh: Vec<&'static str>,
    pages: Pages,
    on: Vec<&'static str>,
    args: Value,
    /// To a question: Yes, No, or Cancel for one that is closed without an answer.
    answer: &'static str,
    /// A link and the file it leads to, where the system has them for everyone.
    link: Option<(&'static str, &'static str)>,
}

impl Case {
    fn new(name: &'static str, call: &'static str, pages: &Pages, files: Files<'static>) -> Self {
        Self {
            name,
            call,
            files: files.to_vec(),
            fresh: vec![],
            pages: pages.clone(),
            on: vec![],
            args: json!({ "on": true, "vise": true }),
            answer: "Yes",
            link: None,
        }
    }

    fn set_up(&self, root: &Path) {
        std::fs::create_dir_all(root.join("bin")).unwrap();
        tree(root, &self.files);
        for file in &self.fresh {
            age(&root.join(file), 0);
        }
        if let Some((link, to)) = self.link {
            crate::testing::link(&root.join(to), &root.join(link));
        }
    }

    /// The same call of this launcher: its answer, and what the player was told.
    fn run(&self, root: &Path) -> (Value, Vec<String>, Base) {
        let mut base = Base::testing(root, Arc::new(self.pages.clone()));
        if self.args["game"] == true {
            base.game_open = || true;
        }
        // The question about Kerosene has Yes first, those about a loss have No.
        let yes = usize::from(self.call != "updateKerosene");
        let button = match self.answer {
            "Yes" => Some(yes),
            "No" => Some(1 - yes),
            _ => None,
        };
        let ui = Script::answering(&[button]);
        let s = settings(&self.on);
        let on = self.args["on"] == true;
        let vise_in = self.args["vise"] == true;
        let bench = !self.args["bench"].is_null();
        let mut closing = None;
        let result = match self.call {
            "oldMods" => {
                old::remove_old_mods(root);
                Value::Null
            }
            "oldSixm" => {
                sixm::remove_old(&base);
                Value::Null
            }
            "vise" => {
                let is_in = vise_files::set(&base, &ui, on).unwrap();
                json!([is_in, vise_files::info(&base, is_in)])
            }
            "menuKey" => {
                let shown = vise_menu::shown(&base);
                vise_menu::initialize(&base);
                let note = base.session().vise_note.clone();
                json!([shown, vise_menu::logged(&base), note])
            }
            "sixm" => json!(sixm::set(&base, &ui, on).unwrap()),
            "kerosene" => {
                let channel = kerosene::Channel::of(&s);
                json!(kerosene::set(&base, &ui, channel, on).unwrap())
            }
            "updateKerosene" => {
                let saved = std::cell::Cell::new(false);
                let keep = || {
                    saved.set(true);
                    Ok(())
                };
                let back = self.args["back"] == true;
                let back = back.then_some(&keep as &dyn Fn() -> Done);
                closing = kerosene::update(&base, &ui, &s, back).unwrap();
                json!(saved.get())
            }
            "package" => {
                let names = self.args["files"].as_array().unwrap();
                let names = names.iter().map(|n| n.as_str().unwrap());
                let files: Vec<_> = names
                    .map(|n| (root.join("from").join(n), root.join("to").join(n)))
                    .collect();
                json!(place::place_all(&root.join("to"), &files).is_ok())
            }
            "radio" => json!(radio::install(&base, &ui).unwrap().is_some()),
            "mods" => {
                let start = catalog::Start {
                    settings: &s,
                    bench,
                    vise_in,
                };
                json!(catalog::set_all(&base, &ui, start).is_ok())
            }
            "update" => {
                let m = catalog::find(self.args["key"].as_str().unwrap()).unwrap();
                closing = catalog::update(&base, &ui, m, &s).unwrap();
                Value::Null
            }
            "delete" => {
                let m = catalog::find(self.args["key"].as_str().unwrap()).unwrap();
                let turn_off = || {
                    ui.told.lock().unwrap().push(format!("{}=Off", m.key));
                    Ok(())
                };
                closing = stopped(delete::delete_mod(&base, &ui, m, turn_off));
                Value::Null
            }
            "deleteFile" => {
                let files = delete::list(&base).unwrap();
                let file = delete::listed(&base, self.args["pick"].as_u64().unwrap() as usize);
                let Some(file) = file else {
                    (&ui as &dyn Ui).say(Kind::Info, vec![text!("msg.noModFiles")]);
                    return (json!([false]), ui.told(), base);
                };
                let done = delete::delete_file(&base, &ui, &file);
                let closed = done.is_ok();
                closing = stopped(done);
                let files = files.iter().map(|file| json!(file));
                // The script has one button for all files, which can only be pressed once one is picked.
                files
                    .chain([closed, false, true].map(Value::from))
                    .collect()
            }
            "order" => match order::list(&base) {
                Ok(rules) => rules
                    .iter()
                    .map(|r| json!([r.name, r.on, r.needs]))
                    .collect(),
                Err(_) => json!("invalid"),
            },
            "quicksave" => {
                let one = |env: &Value| {
                    let env = env.as_object().unwrap().iter();
                    let mut env: Pairs = env
                        .map(|(k, v)| (k.as_str(), v.as_str().unwrap()))
                        .collect();
                    vise_menu::set_story_quicksave(&base, &mut env, &s, bench, vise_in);
                    json!(env.text("JAXE_QUICKSAVE"))
                };
                self.args["envs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(one)
                    .collect()
            }
            call => panic!("{call}"),
        };
        let mut told = ui.told();
        told.extend(closing.map(|text| text.english()));
        (result, told, base)
    }
}

/// What a job's end says about work that failed.
fn stopped(done: Done) -> Option<Text> {
    match done {
        Err(Stop::Failed(lines)) => lines.into_iter().next(),
        _ => None,
    }
}

/// Without line breaks, and with `/` in paths.
fn plain(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.replace('\\', "/")
}

#[test]
fn the_known_folders_and_network_give_the_known_files_and_answers() {
    let place = Place::new("addons-known");
    let dir = place.dir.path();
    let mut cases = vec![];
    vise::old_files(&mut cases, &place.pages);
    vise::vise(&mut cases, &place.pages);
    vise::menu_keys(&mut cases, &place.pages);
    vise::multiplayer(&mut cases, &place.pages);
    mods::packages(&mut cases, &place.pages);
    mods::mods(&mut cases, &place.pages);
    mods::orders(&mut cases, &place.pages);
    mods::deletions(&mut cases, &place.pages);

    let mut all = vec![];
    for case in &cases {
        let (name, root) = (case.name, dir.join(case.name));
        case.set_up(&root);
        let before = content(&root);
        let (result, told, base) = case.run(&root);
        let here = plain(&root.to_string_lossy());
        // Paths start where the install is.
        let plain = |text: &str| plain(text).replace(&here, "");
        let result = match &result {
            Value::Array(list) => list
                .iter()
                .map(|v| v.as_str().map_or(v.clone(), |text| plain(text).into()))
                .collect(),
            value => value.clone(),
        };
        let mut add = |what: &str, value: Value| all.push((format!("{name}, {what}"), value));
        add("answers", result);
        add("tells", told.iter().map(|text| plain(text)).collect());
        if case.call == "vise" {
            let session = base.session();
            let why = session.vise_why.as_ref().map(|why| plain(&why.english()));
            add("conflict", json!(session.vise_conflict));
            add("why", why.into());
        }
        let mut after = content(&root);
        // Where there is no recycle bin.
        after.retain(|file, _| !file.contains(".recycled"));
        let gone = before.keys().filter(|file| !after.contains_key(*file));
        add("takes away", gone.cloned().collect::<Vec<_>>().into());
        let new = after
            .iter()
            .filter(|(file, text)| before.get(*file) != Some(*text));
        add(
            "writes",
            new.map(|(file, text)| json!([file, text])).collect(),
        );
    }
    testing::known_values("addons", &[], all);
}
