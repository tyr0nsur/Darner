//! `darner.exe` started with nothing after its name (a double click): the game. As Darner's
//! own program does, the title's `game_scarlett_master.exe` is looked for beside the program
//! (else in `DARNER_GAME_DIR`), and the start is `darner run <it> --execute`: the console the
//! F1 menu chose, the DLSS files in `dlss\` beside the program, as `run` takes them anyway.
//! No launcher file is needed.
//!
//! A start that fails keeps its window open until Enter is pressed when the window is the
//! program's own (a double click's), so what went wrong can be read.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use darner_core::i18n::{format as tr_format, text as tr};

/// The title's executable.
const GAME: &str = "game_scarlett_master.exe";

/// The command line a bare start runs: `run <game> --execute`, or the text that says where
/// the game was looked for.
pub(crate) fn play_args(program: &OsString) -> Result<Vec<OsString>, String> {
    darner_core::i18n::initialize(None);
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let named = std::env::var_os("DARNER_GAME_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    match find_game(beside.as_deref(), named.as_deref()) {
        Some(game) => Ok(vec![program.clone(), "run".into(), game.into_os_string(), "--execute".into()]),
        None => {
            let folder = beside.map_or_else(String::new, |b| b.display().to_string());
            Err(tr_format("start.no_game", &[&GAME, &folder]))
        }
    }
}

/// The title's executable beside the program, else in the folder `DARNER_GAME_DIR` names.
fn find_game(beside: Option<&Path>, named: Option<&Path>) -> Option<PathBuf> {
    [beside, named].into_iter().flatten().map(|dir| dir.join(GAME)).find(|game| game.is_file())
}

/// Whether this process is alone in its console: started by a double click (a console of its
/// own), not from a shell, which keeps its window.
pub(crate) fn console_is_ours() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::GetConsoleProcessList;
        let mut ids = [0u32; 4];
        // SAFETY: the list has the room it says.
        let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
        count == 1
    }
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
fn running_under_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    // SAFETY: ntdll is already loaded. We only check whether Wine's export exists.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

/// Detach only a private no-argument launch console, after the title starts
/// and only when stdout and stderr are already being copied to the play log.
/// On Wine (including Proton), detaching can stop the play log mid-session.
pub(crate) fn close_own_console_after_start(play_log_ready: bool) {
    #[cfg(windows)]
    if play_log_ready && !running_under_wine() && console_is_ours() {
        use windows_sys::Win32::System::Console::{
            FreeConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
        };
        // SAFETY: this is our own console. The standard handles point to
        // process-owned log pipes, not to the console being detached.
        unsafe {
            let out = GetStdHandle(STD_OUTPUT_HANDLE);
            let err = GetStdHandle(STD_ERROR_HANDLE);
            if FreeConsole() != 0 {
                SetStdHandle(STD_OUTPUT_HANDLE, out);
                SetStdHandle(STD_ERROR_HANDLE, err);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = play_log_ready;
}

/// Says `text` and, in a console of its own, waits for Enter before the window closes.
pub(crate) fn say_and_hold(text: &str) {
    eprintln!("{text}");
    if console_is_ours() {
        eprintln!("{}", tr("start.press_enter_to_close"));
        let _ = std::io::stdin().read_line(&mut String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_is_found_beside_the_program_first_then_in_the_named_folder() {
        let root = std::env::temp_dir().join(format!("darner-bare-start-{}", std::process::id()));
        let (beside, named) = (root.join("beside"), root.join("named"));
        std::fs::create_dir_all(&beside).unwrap();
        std::fs::create_dir_all(&named).unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), None);
        std::fs::write(named.join(GAME), b"").unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), Some(named.join(GAME)));
        std::fs::write(beside.join(GAME), b"").unwrap();
        assert_eq!(find_game(Some(&beside), Some(&named)), Some(beside.join(GAME)));
        assert_eq!(find_game(None, None), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
