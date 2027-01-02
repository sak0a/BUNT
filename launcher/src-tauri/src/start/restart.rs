//! F10's *Restart the game* in the finished engine for RX 6000. Every other engine starts BUNT.exe by itself. This one is
//! a program from before there was a BUNT.exe, and starts a script of PowerShell beside its folder of saves, with
//! `-NoGui`. So while it is the one in use, a script lies there that hands on to BUNT.exe.

use std::fs;
use std::path::{Path, PathBuf};

use crate::ctx::Ctx;
use crate::files;
use crate::saves;
use crate::updates::former::{PROGRAM, SCRIPT};

/// The first line. A file without it is not ours.
const MARK: &str =
    "# Made by BUNT for F10 > Restart the game of the RX 6000 engine. BUNT deletes it.";

/// Beside the saves the engine is started with. The name is fixed in the engine.
fn script(ctx: &Ctx) -> Option<PathBuf> {
    Some(saves::data_root(ctx).parent()?.join(SCRIPT))
}

fn is_ours(file: &Path) -> bool {
    let text = fs::read_to_string(file).unwrap_or_default();
    text.trim_start_matches('\u{feff}').starts_with(MARK)
}

/// Before a start: puts the script there for this engine, and takes it away for every other one. Without it the engine
/// only says that it is not there, so nothing is told here.
pub fn prepare(ctx: &Ctx, engine: &Path) {
    let Some(file) = script(ctx) else { return };
    let program = ctx.install.root.join(PROGRAM);
    if engine != ctx.install.rx6000_engine() || !program.is_file() {
        return clear(ctx);
    }
    if file.exists() && !is_ours(&file) {
        return;
    }
    let program = program.to_string_lossy().replace('\'', "''");
    // With the mark Windows PowerShell reads it as UTF-8.
    let text = format!("\u{feff}{MARK}\r\n& '{program}' @args\r\n");
    let _ = files::write_whole(&file, text.as_bytes());
}

/// When no game runs. Not at the end of one: that may be the restart, which has yet to read it.
pub fn clear(ctx: &Ctx) {
    if let Some(file) = script(ctx).filter(|file| is_ours(file)) {
        let _ = fs::remove_file(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn the_script_is_there_for_the_rx_6000_engine_alone() {
        let t = testing::ctx("start-restart");
        let (own, newest) = (t.ctx.install.rx6000_engine(), t.ctx.install.engine());
        let file = t.dir().join("local/jaxe/jaxe.ps1");
        prepare(&t.ctx, &own);
        assert!(!file.exists(), "nothing to open");
        t.file("jaxe/BUNT.exe", "fixture");
        prepare(&t.ctx, &own);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("BUNT.exe' @args\r\n") && text.starts_with('\u{feff}'));
        prepare(&t.ctx, &own);
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
        prepare(&t.ctx, &newest);
        assert!(!file.exists());
        // One that is not ours stays as it is.
        let other = t.file("local/jaxe/jaxe.ps1", "my own");
        prepare(&t.ctx, &own);
        clear(&t.ctx);
        assert_eq!(fs::read_to_string(other).unwrap(), "my own");
    }
}
