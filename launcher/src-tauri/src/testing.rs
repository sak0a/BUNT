//! For tests: a launcher over a temporary install, and what was found out before (`tests/known`).

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::cli::Options;
use crate::ctx::{Ctx, Window};
use crate::install::Install;
use crate::ui::Pick;

type Events = Arc<Mutex<Vec<(String, Value)>>>;

struct Recorder(Events);

impl Window for Recorder {
    fn emit(&self, event: &str, payload: Value) {
        self.0.lock().unwrap().push((event.to_owned(), payload));
    }

    fn pick(&self, _: Pick) -> Option<PathBuf> {
        None
    }
}

pub struct Test {
    pub ctx: Arc<Ctx>,
    events: Events,
    dir: PathBuf,
}

impl Test {
    /// What the window was told so far.
    pub fn events(&self) -> Vec<(String, Value)> {
        self.events.lock().unwrap().clone()
    }

    /// The folder that holds the install (`bunt`) and the stand-in for `%LOCALAPPDATA%` (`local`).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A path under `dir()` spelled as the launcher does, which shows these: with a backslash on Windows, where a joined
    /// `a/b` would keep its slash.
    pub fn path(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.dir.clone(), |path, part| path.join(part))
    }

    /// Writes a file under `dir()`, with its folders.
    pub fn file(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }
}

impl Deref for Test {
    type Target = Ctx;

    fn deref(&self) -> &Ctx {
        &self.ctx
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// An empty install with a `bunt.ini` of defaults. `name` must be the test's own.
pub fn ctx(name: &str) -> Test {
    ctx_in(temp_dir().join(format!("bunt-test-{}-{name}", std::process::id())))
}

/// The same in this folder, which is made new.
pub fn ctx_in(dir: PathBuf) -> Test {
    let _ = fs::remove_dir_all(&dir);
    let root = dir.join("bunt");
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::create_dir_all(dir.join("local")).unwrap();
    fs::write(root.join("bunt.ini"), "Theme=Red\r\n").unwrap();
    let events = Events::default();
    let install = Install::new(root, dir.join("local"));
    let ctx = Ctx::new(
        install,
        Options::default(),
        Box::new(Recorder(events.clone())),
    );
    Test { ctx, events, dir }
}

/// The temporary folder by its real name. Windows calls it `C:\Users\LONGNA~1\…` for a user with a long name.
pub fn temp_dir() -> PathBuf {
    real(&std::env::temp_dir())
}

/// The folder or file itself: without the links on the way to the temporary folder of macOS, and without the `\\?\` that
/// Windows puts in front.
pub fn real(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    let plain = real.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    plain.map(PathBuf::from).unwrap_or(real)
}

/// A link to a folder or a file, which does not have to be there. On Windows a junction, because those need no rights:
/// they lead to folders only, so for a file it is one to the folder that has it.
pub fn link(to: &Path, at: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        let to = if to.is_file() {
            to.parent().unwrap()
        } else {
            to
        };
        // `mklink` takes a slash for an option.
        let [to, at] = [to, at].map(|path| path.to_string_lossy().replace('/', r"\"));
        let made = Command::new(crate::process::system32("cmd.exe"))
            .args(["/C", "mklink", "/J", &at, &to])
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&made.stderr);
        assert!(made.status.success(), "{at} to {to}: {told}");
    }
}

/// Removes what `link` made.
pub fn unlink(at: &Path) {
    if cfg!(windows) {
        fs::remove_dir(at).unwrap();
    } else {
        fs::remove_file(at).unwrap();
    }
}

/// While this lives, a file or a folder is open for another program (Windows), or without the rights for something.
pub struct Held {
    #[cfg(windows)]
    _files: Vec<fs::File>,
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(unix)]
    mode: u32,
}

impl Held {
    #[cfg(windows)]
    fn new(paths: &[PathBuf], share: u32) -> Self {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS, without which no folder is opened.
        let mut options = fs::File::options();
        options
            .read(true)
            .custom_flags(0x0200_0000)
            .share_mode(share);
        assert!(!paths.is_empty(), "nothing to hold");
        let files = paths.iter().map(|path| options.open(path).unwrap());
        Self {
            _files: files.collect(),
        }
    }

    #[cfg(unix)]
    fn new(path: &Path, mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let before = fs::metadata(path).unwrap().permissions().mode();
        set_mode(path, mode);
        Self {
            path: path.to_owned(),
            mode: before,
        }
    }
}

#[cfg(unix)]
impl Drop for Held {
    fn drop(&mut self) {
        set_mode(&self.path, self.mode);
    }
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// Nobody can read this file, or what is in this folder.
pub fn unreadable(path: &Path) -> Held {
    #[cfg(windows)]
    return Held::new(&[path.to_owned()], 0);
    #[cfg(unix)]
    Held::new(path, 0)
}

/// The files of this folder cannot be removed, renamed or replaced.
pub fn hold(folder: &Path) -> Held {
    #[cfg(windows)]
    {
        let entries = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path());
        let files: Vec<_> = entries.filter(|path| path.is_file()).collect();
        // FILE_SHARE_READ and FILE_SHARE_WRITE, without FILE_SHARE_DELETE.
        Held::new(&files, 3)
    }
    #[cfg(unix)]
    Held::new(folder, 0o555)
}

/// What a test found out must be what `tests/known/<name>.txt` has, line by line. When a change is meant to change it, run
/// the test with `BUNT_WRITE_KNOWN=1` and read the difference in Git before it is committed: that is the review.
pub fn known(name: &str, now: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/known/{name}.txt"));
    let now = now.replace("\r\n", "\n");
    let now = format!("{}\n", now.trim_end());
    if std::env::var_os("BUNT_WRITE_KNOWN").is_some() {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, now).unwrap();
        return;
    }
    let before = fs::read_to_string(&file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    if before == now {
        return;
    }
    let (old, new): (Vec<_>, Vec<_>) = (before.lines().collect(), now.lines().collect());
    let at = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    // From shortly before the first letter that differs.
    let [first, second] = [&old, &new].map(|lines| lines.get(at).copied().unwrap_or_default());
    let same = first
        .chars()
        .zip(second.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let some = |lines: &[&str]| {
        let lines = lines.iter().skip(at).enumerate().take(6);
        lines.fold(String::new(), |all, (i, line)| {
            let from = if i == 0 { same.saturating_sub(60) } else { 0 };
            let part: String = line.chars().skip(from).take(300).collect();
            format!("{all}\n    {part}")
        })
    };
    panic!(
        "{name} is not what it was, from line {}.\n  before:{}\n  now:{}\nIs this meant? BUNT_WRITE_KNOWN=1 writes it to {}",
        at + 1,
        some(&old),
        some(&new),
        file.display()
    );
}

/// The same for one JSON value on each line, after its name. Folders of this run have `@` and their name in place of
/// their path, and every path has `/`, so that each system writes the same file. A long value that was there before is
/// `= ` and the name of the first one.
pub fn known_values(
    name: &str,
    folders: &[(&Path, &str)],
    values: impl IntoIterator<Item = (String, Value)>,
) {
    let mut lines = String::new();
    let mut long: std::collections::HashMap<String, String> = Default::default();
    for (what, value) in values {
        let text = without_folders(value, folders).to_string();
        let first = long.get(&text).cloned();
        if first.is_none() && text.len() > 120 {
            long.insert(text.clone(), what.clone());
        }
        lines += &match first {
            Some(first) => format!("{what} = {first}\n"),
            None => format!("{what}: {text}\n"),
        };
    }
    known(name, &lines);
}

/// See `known_values`.
pub fn without_folders(value: Value, folders: &[(&Path, &str)]) -> Value {
    match value {
        Value::String(mut text) => {
            for (folder, name) in folders {
                text = text.replace(&*folder.to_string_lossy(), &format!("@{name}"));
            }
            Value::String(if folders.is_empty() {
                text
            } else {
                text.replace('\\', "/")
            })
        }
        Value::Array(list) => list
            .into_iter()
            .map(|one| without_folders(one, folders))
            .collect(),
        Value::Object(map) => map
            .into_iter()
            .map(|(key, one)| (key, without_folders(one, folders)))
            .collect(),
        other => other,
    }
}

/// A stand-in for a program: a shell script at `path` that can be started.
#[cfg(unix)]
pub fn program(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{script}\n")).unwrap();
    set_mode(path, 0o755);
}

/// A stand-in for a program on Windows, which starts no scripts: the file that the C# compiler of Windows makes of this
/// source. Each is made once.
pub fn compiled(source: &str) -> Vec<u8> {
    static MADE: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(vec![]);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, program)) = made.iter().find(|(from, _)| from == source) {
        return program.clone();
    }
    let dir = crate::files::TempDir::new("compiled").unwrap();
    let (from, to) = (dir.path().join("a.cs"), dir.path().join("a.exe"));
    fs::write(&from, source).unwrap();
    let windows = std::env::var_os("SystemRoot").unwrap();
    let compiler = Path::new(&windows).join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let mut out = std::ffi::OsString::from("/out:");
    out.push(&to);
    let output = Command::new(compiler)
        .args(["/nologo", "/target:exe"])
        .args([&out, from.as_os_str()])
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{told}");
    let program = fs::read(to).unwrap();
    made.push((source.to_owned(), program.clone()));
    program
}

/// Inert NTFS fixtures only. Compare the entire stream, including its line endings.
#[cfg(all(test, windows))]
pub mod marker {
    use super::*;
    const MARK: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";

    fn stream(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        name.into()
    }

    pub fn mark(path: &Path) {
        fs::write(stream(path), MARK).unwrap();
        check(path);
    }

    pub fn check(path: &Path) {
        assert_eq!(fs::read(stream(path)).unwrap(), MARK, "{}", path.display());
    }
}
