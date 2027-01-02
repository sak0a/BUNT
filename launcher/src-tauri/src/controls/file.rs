//! `bindings.ini` as the engine reads it (`parse` in `gameinput/mnk.rs`), and changes to single lines of it. The
//! player's comments, their order and what this launcher does not change stay as they are.

use std::collections::BTreeMap;

use super::keys::{key, name};
use super::schema;

/// The keys of every control, by the control's name.
pub type Keys = BTreeMap<&'static str, Vec<Binding>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub vk: u8,
    pub scan: u16,
}

impl Binding {
    pub fn plain(vk: u8) -> Self {
        Self { vk, scan: 0 }
    }

    /// The private choice ID for the window. Only the plain name goes before the #.
    pub fn id(&self) -> String {
        let name = name(self.vk);
        if self.scan == 0 {
            name
        } else {
            format!("{name}:{:02X}", self.scan)
        }
    }

    // BoundKey::with_scan keeps a scan only for letters and OEM punctuation. Leave e.g. "1:30" alone.
    pub fn tag(word: &str) -> Option<Self> {
        let (token, scan) = word.split_once(':')?;
        let vk = key(token)?;
        let scan = u16::from_str_radix(scan, 16).ok()?;
        (matches!(vk, b'A'..=b'Z' | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
            && matches!(scan, 1..=0xFE | 0xE001..=0xE0FE))
        .then_some(Self { vk, scan })
    }
}

/// Left out of the file while it has no key: older engines do not know it.
const OPTIONAL: &str = "OnFootHold";

/// How fast the mouse turns the camera.
pub const SENSITIVITY: std::ops::RangeInclusive<f32> = 0.0002..=0.015;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouse {
    pub enabled: bool,
    pub sensitivity: f32,
    pub invert_y: bool,
    /// Whether the camera turns back behind a car: `auto`, `on` or `off`.
    pub auto_center: &'static str,
    pub menu_mouse: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            enabled: true,
            sensitivity: 0.0015,
            invert_y: false,
            auto_center: "auto",
            menu_mouse: true,
        }
    }
}

#[derive(Debug)]
pub struct Read {
    pub keys: Keys,
    pub mouse: Mouse,
    /// The lines the engine skips, by their numbers.
    pub problems: Vec<(usize, String)>,
    /// Older files do not have it, and the engine moves some keys of theirs.
    has_camera: bool,
}

fn on_off(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

fn center(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "auto" | "delay" | "pc" => Some("auto"),
        _ => on_off(value).map(|on| if on { "on" } else { "off" }),
    }
}

const PROMPTS: [&str; 9] = [
    "auto",
    "keyboard",
    "keys",
    "mnk",
    "pc",
    "xbox",
    "gamepad",
    "controller",
    "off",
];

fn positive(value: &str) -> Option<f32> {
    value
        .parse()
        .ok()
        .filter(|n: &f32| n.is_finite() && *n > 0.0)
}

fn scans(comment: &str) -> impl Iterator<Item = Option<Binding>> {
    bunt_names::exact_keys(comment.trim_start())
        .split_whitespace()
        .map(Binding::tag)
}

/// The key of every word with its exact position. Nothing for a word that is no key.
fn each_key(value: &str, comment: &str) -> impl Iterator<Item = Option<Binding>> {
    let mut tags = scans(comment);
    value.split(',').map(move |word| {
        let tag = tags.next().flatten();
        let vk = key(word)?;
        Some(tag.filter(|k| k.vk == vk).unwrap_or(Binding::plain(vk)))
    })
}

fn keys_of(value: &str, comment: &str) -> Option<Vec<Binding>> {
    if value.is_empty() || value.eq_ignore_ascii_case("none") {
        return Some(vec![]);
    }
    each_key(value, comment).collect()
}

fn comment(line: &str) -> &str {
    line.split_once('#').map_or("", |(_, comment)| comment)
}

/// A line's name and value, without its comment. `None` for a line that is empty without it.
fn entry(line: &str) -> Option<Result<(&str, &str), ()>> {
    let line = line.split('#').next().unwrap_or("").trim();
    if line.is_empty() {
        return None;
    }
    let parts = line.split_once('=').ok_or(());
    Some(parts.map(|(name, value)| (name.trim(), value.trim())))
}

fn read_line(
    name: &str,
    value: &str,
    line: &str,
    has_camera: bool,
    keys: &mut Keys,
    mouse: &mut Mouse,
) -> Option<()> {
    match name.to_ascii_lowercase().as_str() {
        "enabled" => mouse.enabled = on_off(value)?,
        "inverty" => mouse.invert_y = on_off(value)?,
        "menumouse" => mouse.menu_mouse = on_off(value)?,
        "vehicleautocenter" => mouse.auto_center = center(value)?,
        "mousesensitivity" => {
            mouse.sensitivity = positive(value)?.clamp(*SENSITIVITY.start(), *SENSITIVITY.end());
        }
        "sensitivity" => return positive(value).map(|_| ()),
        "prompts" => {
            return PROMPTS
                .contains(&value.to_ascii_lowercase().as_str())
                .then_some(());
        }
        // Gone from the engine, which drops the line. Every file saved while it was there has it.
        "aircraftfire" => return keys_of(value, "").map(|_| ()),
        _ => {
            let own = schema().control(name)?;
            put(own, &keys_of(value, comment(line))?, has_camera, keys);
        }
    }
    Some(())
}

/// Gives a control the keys of one of its lines.
fn put(own: &'static str, list: &[Binding], has_camera: bool, keys: &mut Keys) {
    let own_keys = keys.entry(own).or_default();
    if has_camera {
        own_keys.extend(list);
        return;
    }
    // Older files move Ctrl to crouch and R to reload in place. Keep
    // their order alongside the keys already on those actions.
    for &binding in list {
        let (action, key) = match (own, binding.vk) {
            ("View", b'V') => ("View", Binding::plain(b'M')),
            ("LS", 0x11) => ("B", binding),
            ("B", b'R') => ("X", binding),
            _ => (own, binding),
        };
        keys.entry(action).or_default().push(key);
    }
}

/// What the engine makes of the lines it does not take (`parse_player`): each costs only itself.
struct Mended {
    problems: Vec<(usize, String)>,
    /// What counts instead of them, by their index. Nothing for a line that names no control.
    instead: BTreeMap<usize, Option<(&'static str, Vec<Binding>)>>,
    /// Such a line may have been for any control without one, so these get their first keys.
    more: Vec<(&'static str, Vec<Binding>)>,
}

fn mend(text: &str, has_camera: bool) -> Mended {
    let control = |line| match entry(line) {
        Some(Ok((name, value))) => schema().control(name).map(|name| (name, value)),
        _ => None,
    };
    let first = |name: &str| {
        let own = schema().defaults.iter().find(|(own, _)| own == name);
        own.expect("one of them").1.clone()
    };
    let named: Vec<&str> = text.lines().filter_map(|l| Some(control(l)?.0)).collect();
    let mut mended = Mended {
        problems: vec![],
        instead: BTreeMap::new(),
        more: vec![],
    };
    for (i, line) in text.lines().enumerate() {
        let Some(entry) = entry(line) else { continue };
        let (mut keys, mut mouse) = (Keys::new(), Mouse::default());
        let read = entry.ok().and_then(|(name, value)| {
            read_line(name, value, line, has_camera, &mut keys, &mut mouse)
        });
        if read.is_some() {
            continue;
        }
        mended.problems.push((i + 1, line.trim().to_owned()));
        let instead = control(line).map(|(name, value)| {
            let mut keys: Vec<_> = each_key(value, comment(line)).flatten().collect();
            if keys.is_empty() && named.iter().filter(|own| **own == name).count() == 1 {
                keys = first(name);
            }
            (name, keys)
        });
        mended.instead.insert(i, instead);
    }
    if mended.instead.values().any(Option::is_none) {
        let without = (schema().defaults.iter())
            .filter_map(|(name, _)| schema().control(name))
            .filter(|name| !named.contains(name) && *name != OPTIONAL)
            .filter(|name| *name != "Camera" && !is_given(name) && !came_later(name));
        mended.more = without.map(|name| (name, first(name))).collect();
    }
    mended
}

pub fn read(text: &str) -> Read {
    // Even an empty Camera line at the end means the file uses the new layout.
    let has_camera = text.lines().any(
        |line| matches!(entry(line), Some(Ok((name, _))) if name.eq_ignore_ascii_case("Camera")),
    );
    let mended = mend(text, has_camera);
    let mut keys = Keys::new();
    let mut mouse = Mouse::default();
    for (i, line) in text.lines().enumerate() {
        match (mended.instead.get(&i), entry(line)) {
            (Some(Some((name, own))), _) => put(name, own, has_camera, &mut keys),
            (None, Some(Ok((name, value)))) => {
                read_line(name, value, line, has_camera, &mut keys, &mut mouse)
                    .expect("not one of the problems");
            }
            _ => {}
        }
    }
    for (name, own) in &mended.more {
        put(name, own, has_camera, &mut keys);
    }
    fill(&mut keys);
    Read {
        keys,
        mouse,
        problems: mended.problems,
        has_camera,
    }
}

/// The controls that leave a key alone which the player uses for something else.
fn came_later(name: &str) -> bool {
    name.starts_with("Light")
        || name == "FullRT"
        || name.ends_with("Less")
        || name.ends_with("More")
}

/// The controls that have their first keys in every file without a line for them.
fn is_given(name: &str) -> bool {
    matches!(name, "Handbrake" | "Focus" | "RightStickMouse")
        || name.starts_with("Look")
        || name.starts_with("Aircraft")
}

/// What the engine gives a file from before a control was there.
fn fill(keys: &mut Keys) {
    keys.entry("Camera")
        .or_insert_with(|| vec![Binding::plain(b'V')]);
    for (name, defaults) in &schema().defaults {
        if is_given(name) && !keys.contains_key(name.as_str()) {
            keys.insert(name, defaults.clone());
        }
    }
    for (name, defaults) in &schema().defaults {
        let is_taken = |key: &Binding| {
            let others = keys.iter().filter(|(own, _)| !own.starts_with("Aircraft"));
            others
                .flat_map(|(_, keys)| keys)
                .any(|own| own.vk == key.vk)
        };
        if came_later(name) && !keys.contains_key(name.as_str()) && !defaults.iter().any(is_taken) {
            keys.insert(name, defaults.clone());
        }
    }
    // The others have no key without a line.
    for (name, _) in &schema().defaults {
        keys.entry(name).or_default();
    }
}

fn list(keys: &[Binding]) -> String {
    if keys.is_empty() {
        return "none".to_owned();
    }
    let mut text = keys
        .iter()
        .map(|k| name(k.vk))
        .collect::<Vec<_>>()
        .join(", ");
    if keys.iter().any(|k| k.scan != 0) {
        text.push_str(" # bunt-scan");
        for k in keys {
            text.push(' ');
            if k.scan == 0 {
                text.push('-');
            } else {
                text.push_str(&k.id());
            }
        }
    }
    text
}

/// The lines with the ends they have. A file can have both kinds, and none after its last line.
fn lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split_inclusive('\n').map(|line| {
        let own = line.strip_suffix('\n').unwrap_or(line);
        let own = own
            .strip_suffix('\r')
            .filter(|_| own.len() < line.len())
            .unwrap_or(own);
        line.split_at(own.len())
    })
}

/// The end for a new line.
fn end_of(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn push_line(out: &mut String, line: &str, end: &str) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(end);
    }
    out.push_str(line);
    out.push_str(end);
}

/// The engine reads only a leading, case-sensitive "bunt-scan " after the first #.
/// Each word takes a key's place, even a dash or a player's word. A later tag can still match.
fn player_comment(line: &str, name: &str) -> Option<String> {
    let comment = &line[line.find('#')?..];
    let own = comment[1..].trim_start();
    let tags = own.len() - bunt_names::exact_keys(own).len();
    // With the space before them.
    let tags = own
        .get(tags.saturating_sub(1)..)
        .filter(|_| tags < own.len());
    let Some(tags) = tags.filter(|s| s.starts_with(' ') && schema().control(name).is_some()) else {
        return Some(comment.to_owned());
    };
    let mut kept = String::new();
    let mut rest = tags;
    let mut found = false;
    for word in tags.split_whitespace() {
        let (space, tail) = rest.split_once(word).unwrap();
        // A saved scan list precedes the original # comment. Never expose a second scan header.
        if found
            && kept.is_empty()
            && let Some(note) = rest.trim_start().strip_prefix('#')
            && scans(note).flatten().next().is_none()
        {
            return Some(format!("#{note}"));
        }
        rest = tail;
        if Binding::tag(word).is_some() {
            found = true;
        } else if word != "-" || !kept.is_empty() {
            // F10 uses dashes for empty slots. Keep dashes in prose and each word's own spacing.
            kept.push_str(space);
            kept.push_str(word);
        }
    }
    if !found {
        return Some(comment.to_owned());
    }
    (!kept.is_empty()).then(|| format!("#{kept}{rest}"))
}

/// Gives `name` one line with this value, in the place of its first one. `None` takes its lines away. The player's
/// comments behind them stay.
pub fn with(text: &str, name: &str, value: Option<&str>) -> String {
    let mut value = value;
    let mut out = String::with_capacity(text.len() + 32);
    for (line, end) in lines(text) {
        let is_own = matches!(entry(line), Some(Ok((own, _))) if own.eq_ignore_ascii_case(name));
        if !is_own {
            out.push_str(line);
            out.push_str(end);
            continue;
        }
        let comment = player_comment(line, name);
        if let Some(value) = value.take() {
            out.push_str(&format!("{name} = {value}"));
            if let Some(comment) = comment {
                out.push(' ');
                out.push_str(&comment);
            }
        } else if let Some(comment) = comment {
            out.push_str(&comment);
        } else {
            continue;
        }
        out.push_str(end);
    }
    if let Some(value) = value {
        push_line(&mut out, &format!("{name} = {value}"), end_of(text));
    }
    out
}

fn with_keys(text: &str, name: &str, keys: &[Binding]) -> String {
    let value = (name != OPTIONAL || !keys.is_empty()).then(|| list(keys));
    with(text, name, value.as_deref())
}

/// The file with other keys for these controls. Every other control keeps the keys it had, also those the engine works
/// out for controls without a line, which can depend on the ones that change.
pub fn with_changes(text: &str, changes: &Keys) -> String {
    let before = read(text);
    let mut wanted = before.keys;
    wanted.extend(changes.iter().map(|(name, keys)| (*name, keys.clone())));
    let mut out = text.to_owned();
    for (name, keys) in &wanted {
        // Make the camera explicit first. The second pass then fixes only keys that actually moved,
        // leaving the other actions' lines (including their scans) alone even in an old file.
        if changes.contains_key(name) || (!before.has_camera && *name == "Camera") {
            out = with_keys(&out, name, keys);
        }
    }
    keeping(out, &wanted)
}

/// The file with other settings. The keys stay, also those that hang on a wrong line one of the settings had.
pub fn with_settings(text: &str, settings: &[(&'static str, String)]) -> String {
    let new = settings
        .iter()
        .fold(text.to_owned(), |text, (name, value)| {
            with(&text, name, Some(value))
        });
    keeping(new, &read(text).keys)
}

fn keeping(mut text: String, wanted: &Keys) -> String {
    let now = read(&text).keys;
    for (name, keys) in wanted {
        if now[name] != *keys {
            text = with_keys(&text, name, keys);
        }
    }
    text
}

/// The file with the lines the engine does not take turned into comments, and behind each what the engine reads of it.
/// The keys in the game stay as they are.
pub fn repaired(text: &str) -> String {
    let before = read(text);
    let mended = mend(text, before.has_camera);
    let mut out = String::with_capacity(text.len() + 64);
    let line = |name: &str, keys: &[Binding]| format!("{name} = {}", list(keys));
    for (i, (own, end)) in lines(text).enumerate() {
        let Some(instead) = mended.instead.get(&i) else {
            out.push_str(own);
            out.push_str(end);
            continue;
        };
        out.push_str(&format!("# {own}{end}"));
        if let Some((name, keys)) = instead
            && !keys.is_empty()
        {
            push_line(&mut out, &line(name, keys), end_of(text));
        }
    }
    for (name, keys) in &mended.more {
        push_line(&mut out, &line(name, keys), end_of(text));
    }
    keeping(out, &before.keys)
}
