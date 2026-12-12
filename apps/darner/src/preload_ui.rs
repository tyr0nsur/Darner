//! The window shown while a start preloads the shaders (`preload::start`): what step it is
//! at, how far, about how long it still takes, and two buttons: play now (the preload stops,
//! what it made is kept, and the next preload goes on from there) or quit (nothing starts).
//!
//! The work is `darner preload <exe> <scope> --record` in a process of its own, as before;
//! this reads the lines it prints (they still go to the console too, when there is one) and
//! shows them as a bar. The preload has two steps (`preload.rs`): the shaders translated into
//! the shader cache, then the pipelines made in processes of their own.
//!
//! The window says what the preload is doing as well as how far: the time in the step, and a
//! note when the count of pipelines has stood still for a minute (a large pipeline, not a
//! hang: the preload's own watchdog ends a process that says nothing for three). The
//! preload's lines, printed and logged, are also written to
//! `<Darner folder>\logs\darner-preload-<time>-<pid>.log`, which a player can attach to a report.
//!
//! Drawn by hand with GDI in the project's colours, so it needs no manifest and no common
//! controls.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use darner_core::i18n::{format as tr_format, text as tr};

use crate::preload_gate::{self, Control};

/// How the preload ended.
pub(crate) enum Outcome {
    /// It ran to its end (or could not be started).
    Finished(std::io::Result<ExitStatus>),
    /// "Play now": stopped by the player; what was made is kept.
    PlayNow,
    /// The window was closed or "Quit" pressed: nothing is started.
    Quit,
}

/// The steps of a preload, as the window names them.
const STEPS: [&str; 2] = ["preload.step.translate", "preload.step.build"];

/// What the preload prints, `preload.rs`: before step 1, its progress, its end, and step 2's.
const SCOPE_LINE: &str = "Pipelines to preload: ";
const TRANSLATING: &str = "translating shaders: ";
const TRANSLATED: &str = " shaders translated in ";
const LISTED: &str = " pipelines listed, ";
const MAKING: &str = "making pipelines: ";
const DONE_LINE: &str = "preload done in ";

/// What the preload is doing, from the last line that said.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Activity {
    None,
    /// Making pipelines; a slow one takes seconds.
    Building,
}

/// A count of pipelines standing still this long gets a note.
const STILL_AFTER: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct Progress {
    /// 0 before the first line, then 1 or 2 ([`STEPS`]).
    step: usize,
    done: u64,
    total: u64,
    /// When the step's first count came, for the time left.
    since: Option<Instant>,
    /// When the step began, for the time in it.
    step_since: Option<Instant>,
    /// When the count last changed.
    changed: Option<Instant>,
    activity: Activity,
    /// The preload's last line (`preload done in`) was seen.
    finished: bool,
}

impl Progress {
    const NEW: Progress =
        Progress { step: 0, done: 0, total: 0, since: None, step_since: None, changed: None, activity: Activity::None, finished: false };
}

static PROGRESS: Mutex<Progress> = Mutex::new(Progress::NEW);
/// The log file of this preload, for the window.
static LOG_PATH: Mutex<String> = Mutex::new(String::new());
/// `DARNER_PRELOAD_RESUME`: what the last preload left (the window says so), empty when nothing.
static RESUME: Mutex<String> = Mutex::new(String::new());
/// The preload's process ended by itself.
static ENDED: AtomicBool = AtomicBool::new(false);
/// 0: nothing chosen; 1: play now; 2: quit.
static CHOICE: AtomicU8 = AtomicU8::new(0);
/// The button under the pointer: 0 none, 1 play now, 2 quit, 3 to 6 the presets, 7 pause.
static HOVER: AtomicU8 = AtomicU8::new(0);
/// The preload's controls (`DARNER_PRELOAD_CONTROLS=1`): the pipe to its stdin, the load
/// asked for in percent, and whether it is paused. Only the window changes them.
static CONTROL: Mutex<Option<ChildStdin>> = Mutex::new(None);
static LOAD: AtomicUsize = AtomicUsize::new(100);
static PAUSED: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tells the preload (one line on its stdin). A preload that is gone is not an error here.
fn send(control: Control) {
    if let Some(pipe) = lock(&CONTROL).as_mut() {
        let _ = writeln!(pipe, "{}", control.line()).and_then(|()| pipe.flush());
    }
}

/// A preset button or the pause button was pressed.
fn control(what: Control) {
    match what {
        Control::Limit(p) => LOAD.store(p, Ordering::Relaxed),
        Control::Pause => PAUSED.store(true, Ordering::Relaxed),
        Control::Go => PAUSED.store(false, Ordering::Relaxed),
    }
    send(what);
}

fn progress() -> Progress {
    lock(&PROGRESS).clone()
}

/// `<done> of <total>` at the start of `text`.
fn count_of(text: &str) -> Option<(u64, u64)> {
    let (done, rest) = text.split_once(" of ")?;
    let total: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((done.trim().parse().ok()?, total.parse().ok()?))
}

/// The number right before `word` in `line`.
fn number_before(line: &str, word: &str) -> Option<u64> {
    let before = &line[..line.find(word)?];
    let digits: String = before.trim_end().chars().rev().take_while(char::is_ascii_digit).collect();
    digits.chars().rev().collect::<String>().parse().ok()
}

/// The number `line` starts with.
fn leading_number(line: &str) -> Option<u64> {
    line.split(' ').next()?.parse().ok()
}

/// The preload is at `step` with `done` of `total`.
fn at(step: usize, done: u64, total: u64, p: &mut Progress) {
    let now = Instant::now();
    if p.step != step {
        p.since = None;
        p.step_since = Some(now);
        p.changed = Some(now);
        p.activity = if step == 2 { Activity::Building } else { Activity::None };
    }
    if p.since.is_none() && done > 0 {
        p.since = Some(now);
    }
    if (p.done, p.total) != (done, total) {
        p.changed = Some(now);
    }
    (p.step, p.done, p.total) = (step, done, total);
}

/// What a line the preload printed says of its progress (`preload.rs` `run`, `Progress::line`
/// and `make_pipelines`); any other line changes nothing.
fn note(line: &str, p: &mut Progress) {
    let line = line.trim_end();
    if line.starts_with(SCOPE_LINE) {
        // Step 1 begins; its total comes with its first count.
        if p.step == 0 {
            at(1, 0, 0, p);
        }
    } else if let Some((done, total)) = line.strip_prefix(TRANSLATING).and_then(count_of) {
        at(1, done, total, p);
    } else if line.contains(TRANSLATED) {
        // The end of step 1: `<total> shaders translated in <s> s (<n> do not translate)`.
        let total = leading_number(line).unwrap_or(p.total);
        at(1, total, total, p);
    } else if line.contains(LISTED) {
        // `... ; <n> to make, <jobs> processes`: step 2 and its total.
        at(2, 0, number_before(line, " to make").unwrap_or(0), p);
    } else if let Some((done, total)) = line.strip_prefix(MAKING).and_then(count_of) {
        at(2, done, total, p);
    } else if line.starts_with(DONE_LINE) {
        p.finished = true;
    }
}

/// Where the preload stands now, as the record `DARNER_PRELOAD_RESUME` keeps (`preload_resume`).
pub(crate) fn partial() -> crate::preload_resume::Partial {
    let p = progress();
    crate::preload_resume::Partial { step: p.step as u8, done: p.done, total: p.total, finished: p.finished }
}

/// What the window says of an earlier preload that stopped: "resuming: 63,000 pipelines were left".
pub(crate) fn set_resume(left: Option<crate::preload_resume::Left>) {
    let text = match left {
        Some(l) => tr_format(if l.files { "preload.resume_shaders" } else { "preload.resume_pipelines" }, &[&grouped(l.count)]),
        None => tr("preload.resume").to_owned(),
    };
    *lock(&RESUME) = text;
}

/// `n` with a comma every three digits.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "about 32 min left" from the step's own pace, once there is enough of it to go by.
fn time_left(p: &Progress, now: Instant) -> Option<String> {
    let secs = now.duration_since(p.since?).as_secs_f64();
    if secs < 8.0 || p.done == 0 || p.total <= p.done {
        return None;
    }
    let left = secs * (p.total - p.done) as f64 / p.done as f64;
    Some(if left < 90.0 {
        tr("preload.progress.minute_left").to_owned()
    } else {
        tr_format("preload.progress.minutes_left", &[&format!("{:.0}", left / 60.0)])
    })
}

/// "7:05" or "1:02:09".
fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The line naming what the preload is doing, for the window; `None` when it has nothing to
/// say. After [`STILL_AFTER`] without a new count of pipelines one in the making is said to
/// be slow, not stuck.
fn activity_line(p: &Progress, now: Instant) -> Option<String> {
    match p.activity {
        Activity::None => None,
        Activity::Building => Some(match p.changed.map(|c| now.duration_since(c)).filter(|q| *q >= STILL_AFTER) {
            Some(quiet) => tr_format("preload.activity.still_working", &[&quiet.as_secs()]),
            None => tr("preload.activity.building").to_owned(),
        }),
    }
}

/// The lines of the window for `p`: the step with the time in it, the count under the bar,
/// and what it is doing.
fn lines(p: &Progress, now: Instant) -> (String, String, String) {
    let activity = activity_line(p, now).unwrap_or_default();
    if p.step == 0 {
        return (tr("preload.progress.starting").to_owned(), tr("preload.progress.reading_cache").to_owned(), activity);
    }
    let mut step = tr_format("preload.progress.step", &[&p.step, &STEPS.len(), &tr(STEPS[p.step - 1])]);
    if let Some(began) = p.step_since {
        step = tr_format("preload.progress.step_time", &[&step, &clock(now.duration_since(began).as_secs())]);
    }
    if p.total == 0 {
        return (step, tr("preload.progress.counting").to_owned(), activity);
    }
    let what = if p.step == 1 { "preload.progress.shaders" } else { "preload.progress.pipelines" };
    let mut count =
        tr_format("preload.progress.count", &[&grouped(p.done), &grouped(p.total), &tr(what), &(p.done.min(p.total) * 100 / p.total)]);
    if let Some(left) = time_left(p, now) {
        count.push_str("  ");
        count.push_str(&left);
    }
    (step, count, activity)
}

/// `seconds` since 1970 as `YYYYMMDD-HHMMSS` (UTC), for a log's name.
fn stamp(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // (Howard Hinnant's civil-from-days.)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// The log file prefix; the five newest of them are kept.
const LOG_PREFIX: &str = "darner-preload-";

/// Where this preload's log goes: `<logs>\darner-preload-<time>-<pid>.log`, the five newest
/// of those kept. `None` when the folder cannot be made (the lines then go to the console only).
fn log_path_in(logs: &Path, now: u64, pid: u32) -> Option<PathBuf> {
    std::fs::create_dir_all(logs).ok()?;
    let mut old: Vec<_> = std::fs::read_dir(logs)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name().to_str().is_some_and(|n| n.starts_with(LOG_PREFIX) && n.ends_with(".log"))
                && e.file_type().is_ok_and(|t| t.is_file())
        })
        .map(|e| (e.file_name(), e.path()))
        .collect();
    // The stamp in the name sorts by time.
    old.sort();
    for (_, gone) in old.iter().rev().skip(4) {
        let _ = std::fs::remove_file(gone);
    }
    Some(logs.join(format!("{LOG_PREFIX}{}-{pid}.log", stamp(now))))
}

/// The log of this preload in the Darner folder's `logs` (`darner_core::folders::home`).
fn log_path() -> Option<PathBuf> {
    let logs = darner_core::folders::home()?.join("logs");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    log_path_in(&logs, now, std::process::id())
}

/// Reads `from` line by line: each line goes to `echo` (the console and the progress), and
/// to the log file. The preload logs to its stderr only, so both streams go to the file.
fn read_lines(from: impl std::io::Read, file: Option<&Mutex<std::fs::File>>, mut echo: impl FnMut(&str)) {
    for line in BufReader::new(from).lines().map_while(Result::ok) {
        echo(&line);
        if let Some(file) = file {
            let _ = writeln!(lock(file), "{line}");
        }
    }
}

/// Runs `darner preload <exe> <scope> --record` with `program` and shows its window until it
/// ends or the player chooses. Without a window (none could be made) it runs to its end.
pub(crate) fn run(program: &Path, exe: &Path, scope: &str) -> Outcome {
    *lock(&PROGRESS) = Progress::NEW;
    ENDED.store(false, Ordering::Relaxed);
    CHOICE.store(0, Ordering::Relaxed);
    HOVER.store(0, Ordering::Relaxed);
    let controls = preload_gate::enabled();
    LOAD.store(preload_gate::start_percent(), Ordering::Relaxed);
    PAUSED.store(false, Ordering::Relaxed);
    let log = log_path();
    *lock(&LOG_PATH) = log.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let mut command = Command::new(program);
    command.arg("preload").arg(exe).arg(scope).arg("--record");
    // The window's buttons write their lines here; without the controls the preload reads nothing.
    command.stdin(if controls { Stdio::piped() } else { Stdio::null() });
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Console::GetConsoleWindow;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Without a console of ours the preload would open one of its own: its lines are
        // shown here, so it gets none. With one it shares ours (Ctrl+C ends both).
        // SAFETY: a plain query.
        if unsafe { GetConsoleWindow() }.is_null() {
            command.creation_flags(CREATE_NO_WINDOW);
        }
    }
    let child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return Outcome::Finished(Err(e)),
    };
    *lock(&CONTROL) = child.stdin.take();
    let file = log
        .as_ref()
        .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())
        .map(|f| std::sync::Arc::new(Mutex::new(f)));
    let err_file = file.clone();
    // `writeln!`, not `println!`: a console that is gone must not end the start.
    let reader = child.stdout.take().map(|out| {
        std::thread::spawn(move || {
            read_lines(out, file.as_deref(), |line| {
                let _ = writeln!(std::io::stdout(), "{line}");
                note(line, &mut lock(&PROGRESS));
            });
            ENDED.store(true, Ordering::Relaxed);
        })
    });
    let err_reader = child.stderr.take().map(|err| {
        std::thread::spawn(move || {
            read_lines(err, err_file.as_deref(), |line| {
                let _ = writeln!(std::io::stderr(), "{line}");
            });
        })
    });
    window::show();
    let choice = CHOICE.load(Ordering::Relaxed);
    if choice != 0 && !ENDED.load(Ordering::Relaxed) {
        // The preload makes pipelines in processes of its own: all of them go.
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    *lock(&CONTROL) = None;
    let status = child.wait();
    if let Some(reader) = reader {
        let _ = reader.join();
    }
    if let Some(reader) = err_reader {
        let _ = reader.join();
    }
    if let Some(log) = &log {
        let _ = writeln!(std::io::stdout(), "{}", tr_format("preload.log", &[&log.display()]));
    }
    match choice {
        1 => Outcome::PlayNow,
        2 => Outcome::Quit,
        _ => Outcome::Finished(status),
    }
}

mod window {
    use super::{CHOICE, ENDED, HOVER, LOAD, Ordering, PAUSED, control, lines, preload_gate, progress};
    use crate::preload_gate::Control;
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject,
        DrawTextW, EndPaint, FillRect, FrameRect, HDC, InvalidateRect, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AdjustWindowRect, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
        GetMessageW, GetSystemMetrics, IDC_ARROW, KillTimer, LoadCursorW, LoadIconW, MSG, PostQuitMessage, RegisterClassExW,
        SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY,
        WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_TIMER, WNDCLASSEXW, WS_CAPTION, WS_MINIMIZEBOX,
        WS_SYSMENU,
    };

    /// The client area at 96 dots an inch.
    const SIZE: (i32, i32) = (600, 306);
    const MARGIN: i32 = 26;
    /// Play now and Quit, at 96 dots an inch: left, top, right, bottom.
    const PLAY: [i32; 4] = [SIZE.0 - MARGIN - 160, 226, SIZE.0 - MARGIN, 262];
    const QUIT: [i32; 4] = [SIZE.0 - MARGIN - 160 - 12 - 96, 226, SIZE.0 - MARGIN - 160 - 12, 262];
    /// With the controls (`DARNER_PRELOAD_CONTROLS=1`) the window is this much taller: a line
    /// with the load and a row of buttons above Play now and Quit.
    const CONTROLS_HEIGHT: i32 = 52;
    /// The load presets in percent, left to right (the last is "no limit").
    const PRESETS: [usize; 4] = [10, 50, 80, 100];
    /// The pause button, at the right of the preset row.
    const PAUSE: [i32; 4] = [SIZE.0 - MARGIN - 120, 246, SIZE.0 - MARGIN, 270];
    /// Preset `i`'s button.
    fn preset(i: usize) -> [i32; 4] {
        let left = MARGIN + 64 * i as i32;
        [left, 246, left + 56, 270]
    }
    /// What is added to the window's height and to the two buttons' place.
    fn extra() -> i32 {
        if preload_gate::enabled() { CONTROLS_HEIGHT } else { 0 }
    }
    fn lowered(at: [i32; 4]) -> [i32; 4] {
        [at[0], at[1] + extra(), at[2], at[3] + extra()]
    }
    const DT_LEFT: u32 = 0x0;
    const DT_CENTER: u32 = 0x1;
    const DT_RIGHT: u32 = 0x2;
    const DT_VCENTER: u32 = 0x4;
    const DT_SINGLELINE: u32 = 0x20;
    const DT_NOPREFIX: u32 = 0x800;
    const DT_PATH_ELLIPSIS: u32 = 0x4000;
    const DT_END_ELLIPSIS: u32 = 0x8000;

    const fn rgb(r: u32, g: u32, b: u32) -> u32 {
        r | g << 8 | b << 16
    }
    const BACK: u32 = rgb(13, 20, 15);
    const TRACK: u32 = rgb(30, 42, 34);
    const GREEN: u32 = rgb(84, 210, 58);
    const GREEN_HOT: u32 = rgb(120, 232, 92);
    const WHITE: u32 = rgb(240, 246, 241);
    const SOFT: u32 = rgb(160, 182, 167);
    const DIM: u32 = rgb(122, 142, 128);
    const EDGE: u32 = rgb(70, 92, 76);
    const INK: u32 = rgb(8, 22, 10);

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn dpi() -> i32 {
        // SAFETY: a plain query.
        (unsafe { GetDpiForSystem() } as i32).max(96)
    }

    fn scaled(v: i32) -> i32 {
        v * dpi() / 96
    }

    fn rect(at: [i32; 4]) -> RECT {
        RECT { left: scaled(at[0]), top: scaled(at[1]), right: scaled(at[2]), bottom: scaled(at[3]) }
    }

    /// The button at a point of the client area (pixels): 1 play now, 2 quit, 3 to 6 the load
    /// presets, 7 pause or resume, 0 none.
    fn button_at(x: i32, y: i32) -> u8 {
        let inside = |r: RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if inside(rect(lowered(PLAY))) {
            1
        } else if inside(rect(lowered(QUIT))) {
            2
        } else if extra() > 0 {
            if let Some(i) = (0..PRESETS.len()).find(|&i| inside(rect(preset(i)))) {
                3 + i as u8
            } else if inside(rect(PAUSE)) {
                7
            } else {
                0
            }
        } else {
            0
        }
    }

    /// A button with a label: filled when `on`, framed otherwise.
    ///
    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn small(dc: HDC, at: [i32; 4], label: &str, on: bool, hot: bool) {
        unsafe {
            let r = rect(at);
            if on {
                fill(dc, &r, if hot { GREEN_HOT } else { GREEN });
            } else {
                if hot {
                    fill(dc, &r, TRACK);
                }
                let edge = CreateSolidBrush(EDGE);
                FrameRect(dc, &r, edge);
                DeleteObject(edge);
            }
            text(dc, label, at, 14, if on { 600 } else { 400 }, if on { INK } else { SOFT }, DT_CENTER | DT_VCENTER);
        }
    }

    /// A load preset or the pause button was pressed.
    fn pressed_control(button: u8) {
        match button {
            3..=6 => control(Control::Limit(PRESETS[button as usize - 3])),
            _ if PAUSED.load(Ordering::Relaxed) => control(Control::Go),
            _ => control(Control::Pause),
        }
    }

    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn fill(dc: HDC, r: &RECT, colour: u32) {
        unsafe {
            let brush = CreateSolidBrush(colour);
            FillRect(dc, r, brush);
            DeleteObject(brush);
        }
    }

    /// # Safety
    /// `dc` is a device context to draw into.
    unsafe fn text(dc: HDC, what: &str, at: [i32; 4], size: i32, weight: i32, colour: u32, format: u32) {
        unsafe {
            let chinese = darner_core::i18n::language().starts_with("zh");
            let face = wide(if chinese { "Microsoft YaHei UI" } else { "Segoe UI" });
            let font = CreateFontW(-scaled(size), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            let old = SelectObject(dc, font);
            SetTextColor(dc, colour);
            let mut r = rect(at);
            let w = wide(what);
            DrawTextW(dc, w.as_ptr(), -1, &mut r, format | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            DeleteObject(font);
        }
    }

    /// # Safety
    /// `dc` is a device context the size of the client area.
    unsafe fn paint(dc: HDC, client: &RECT) {
        let p = progress();
        let (mut step, count, activity) = lines(&p, Instant::now());
        let log = super::lock(&super::LOG_PATH).clone();
        let resume = super::lock(&super::RESUME).clone();
        if !resume.is_empty() {
            step = format!("{step}  -  {resume}");
        }
        let hover = HOVER.load(Ordering::Relaxed);
        unsafe {
            fill(dc, client, BACK);
            // A green line along the top, the project's colour.
            fill(dc, &RECT { left: 0, top: 0, right: client.right, bottom: scaled(3) }, GREEN);
            SetBkMode(dc, 1);
            let right = SIZE.0 - MARGIN;
            text(dc, super::tr("preload.title"), [MARGIN, 20, right, 52], 24, 600, WHITE, DT_LEFT);
            text(dc, crate::header::build_name(), [MARGIN, 30, right, 50], 13, 400, DIM, DT_RIGHT);
            text(dc, &step, [MARGIN, 58, right, 80], 15, 400, SOFT, DT_LEFT | DT_END_ELLIPSIS);
            let bar = rect([MARGIN, 92, right, 104]);
            fill(dc, &bar, TRACK);
            if p.total > 0 {
                let width = i64::from(bar.right - bar.left) * p.done.min(p.total) as i64 / p.total as i64;
                fill(dc, &RECT { right: bar.left + width as i32, ..bar }, GREEN);
            }
            text(dc, &count, [MARGIN, 114, right, 136], 15, 400, WHITE, DT_LEFT);
            text(dc, &activity, [MARGIN, 138, right, 158], 13, 400, SOFT, DT_LEFT);
            text(dc, super::tr("preload.description"), [MARGIN, 172, right, 192], 13, 400, DIM, DT_LEFT);
            text(dc, super::tr("preload.play_now_description"), [MARGIN, 192, right, 212], 13, 400, DIM, DT_LEFT);
            if !log.is_empty() {
                let shown = super::tr_format("preload.log", &[&log]);
                text(dc, &shown, [MARGIN, 276 + extra(), right, 296 + extra()], 11, 400, DIM, DT_LEFT | DT_PATH_ELLIPSIS);
            }
            if extra() > 0 {
                let (load, paused) = (LOAD.load(Ordering::Relaxed), PAUSED.load(Ordering::Relaxed));
                let now = if paused {
                    super::tr_format("preload.load_paused", &[&load])
                } else if load >= 100 {
                    super::tr("preload.load_max").to_string()
                } else {
                    super::tr_format("preload.load_now", &[&load])
                };
                text(dc, &now, [MARGIN, 218, right, 240], 13, 400, SOFT, DT_LEFT);
                for (i, p) in PRESETS.iter().enumerate() {
                    let label = if *p >= 100 { super::tr("preload.load_max_button").to_string() } else { format!("{p} %") };
                    small(dc, preset(i), &label, load == *p, hover as usize == 3 + i);
                }
                let label = super::tr(if paused { "preload.resume_button" } else { "preload.pause" });
                small(dc, PAUSE, label, paused, hover == 7);
            }
            let (play_at, quit_at) = (lowered(PLAY), lowered(QUIT));
            let play = rect(play_at);
            fill(dc, &play, if hover == 1 { GREEN_HOT } else { GREEN });
            text(dc, super::tr("preload.play_now"), play_at, 15, 600, INK, DT_CENTER | DT_VCENTER);
            let quit = rect(quit_at);
            if hover == 2 {
                fill(dc, &quit, TRACK);
            }
            let edge = CreateSolidBrush(EDGE);
            FrameRect(dc, &quit, edge);
            DeleteObject(edge);
            text(dc, super::tr("preload.quit"), quit_at, 15, 400, SOFT, DT_CENTER | DT_VCENTER);
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let point = || ((lparam & 0xFFFF) as i16 as i32, (lparam >> 16 & 0xFFFF) as i16 as i32);
        unsafe {
            match message {
                WM_ERASEBKGND => return 1,
                WM_PAINT => {
                    let mut ps: PAINTSTRUCT = std::mem::zeroed();
                    let dc = BeginPaint(hwnd, &mut ps);
                    let mut client: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    // Drawn off screen and copied over, so nothing flickers.
                    let mem = CreateCompatibleDC(dc);
                    let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
                    let old = SelectObject(mem, bitmap);
                    paint(mem, &client);
                    BitBlt(dc, 0, 0, client.right, client.bottom, mem, 0, 0, SRCCOPY);
                    SelectObject(mem, old);
                    DeleteObject(bitmap);
                    DeleteDC(mem);
                    EndPaint(hwnd, &ps);
                    return 0;
                }
                WM_TIMER => {
                    if ENDED.load(Ordering::Relaxed) {
                        DestroyWindow(hwnd);
                    } else {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    return 0;
                }
                WM_MOUSEMOVE => {
                    let (x, y) = point();
                    let over = button_at(x, y);
                    if HOVER.swap(over, Ordering::Relaxed) != over {
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    }
                    return 0;
                }
                WM_LBUTTONUP => {
                    let (x, y) = point();
                    let pressed = button_at(x, y);
                    if pressed >= 3 {
                        // A load preset or pause: the window stays.
                        pressed_control(pressed);
                        InvalidateRect(hwnd, std::ptr::null(), 0);
                    } else if pressed != 0 {
                        CHOICE.store(pressed, Ordering::Relaxed);
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
                // No key plays now: the window comes to the front when it opens, and an Enter
                // meant for another window (2026-12-10: 2.3 min into 83,495 pipelines) skipped
                // the preload and left them all to the game's loading screen. Play now is a click.
                WM_CLOSE => {
                    CHOICE.store(2, Ordering::Relaxed);
                    DestroyWindow(hwnd);
                    return 0;
                }
                WM_DESTROY => {
                    KillTimer(hwnd, 1);
                    PostQuitMessage(0);
                    return 0;
                }
                _ => {}
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
    }

    /// Shows the window and returns once it is gone: the preload ended, or a choice was made.
    /// Without a window it waits for the preload's end.
    pub(super) fn show() {
        // SAFETY: a window of our own class on this thread, with its message loop.
        let made = unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = wide("DarnerPreload");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(proc),
                hInstance: instance,
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                // The program's own icon (the first in its resources, `build.rs`).
                hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassExW(&wc);
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut r = RECT { left: 0, top: 0, right: scaled(SIZE.0), bottom: scaled(SIZE.1 + extra()) };
            AdjustWindowRect(&mut r, style, 0);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let (x, y) = ((GetSystemMetrics(SM_CXSCREEN) - w) / 2, (GetSystemMetrics(SM_CYSCREEN) - h) / 2);
            let title = wide(&format!("Darner {}", crate::header::build_name()));
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                x.max(0),
                y.max(0),
                w,
                h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                use std::io::Write;
                let _ = writeln!(
                    std::io::stdout(),
                    "(The preload's window could not be made: {}. It goes on here.)",
                    std::io::Error::last_os_error()
                );
            } else {
                SetTimer(hwnd, 1, 250, None);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            !hwnd.is_null()
        };
        if !made {
            while !ENDED.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(lines_in: &[&str]) -> Progress {
        let mut p = Progress::NEW;
        for line in lines_in {
            note(line, &mut p);
        }
        p
    }

    /// The lines as `preload.rs` prints them (`run`, `Progress::line`, `make_pipelines`).
    const SCOPE: &str = "Pipelines to preload: every listed pipeline (--all)";
    const LISTED_LINE: &str = "83559 pipelines listed, 83559 to preload (12 without a stored shader); \
         21000 made before (0123456789abcdef), 40 the same as another, 3 bad; 62500 to make, 10 processes";

    #[test]
    fn the_preloads_lines_are_read_as_steps_and_counts() {
        // the explanation and anything before the scope line: still starting
        let p = after(&["", "Preloading on 8 threads at a time (DARNER_PRELOAD_JOBS / --jobs)."]);
        assert_eq!((p.step, p.done, p.total), (0, 0, 0));
        // step 1 begins with the scope line, its total with its first count
        let p = after(&[SCOPE]);
        assert_eq!((p.step, p.done, p.total), (1, 0, 0));
        let p = after(&[SCOPE, "translating shaders: 812 of 2410, 17 s"]);
        assert_eq!((p.step, p.done, p.total), (1, 812, 2410));
        // its end line fills the bar, also when no count came
        let p = after(&[SCOPE, "translating shaders: 812 of 2410, 17 s", "2410 shaders translated in 40 s (3 do not translate)"]);
        assert_eq!((p.step, p.done, p.total), (1, 2410, 2410));
        let p = after(&[SCOPE, "0 shaders translated in 0 s (0 do not translate)"]);
        assert_eq!((p.step, p.done, p.total), (1, 0, 0));
        // step 2: its total from the listed line, then the counts
        let p = after(&[SCOPE, "2410 shaders translated in 40 s (3 do not translate)", LISTED_LINE]);
        assert_eq!((p.step, p.done, p.total, p.activity), (2, 0, 62500, Activity::Building));
        let p = after(&[SCOPE, LISTED_LINE, "making pipelines: 3000 of 62500, 95 s"]);
        assert_eq!((p.step, p.done, p.total), (2, 3000, 62500));
        // other lines change nothing
        let p = after(&[
            LISTED_LINE,
            "making pipelines: 3000 of 62500, 95 s",
            "pipeline 12 0123456789abcdef0123456789abcdef: exit code: 0xc0000005",
            "a process to make pipelines ended before it began one (exit code: 1); again in 2 s",
            "40 pipelines were not made (their processes ended early); making them again, round 2 of 5",
            "every pipeline to make answered after 2 rounds",
            "62500 made in 900 s (5 have no host pipeline, 1 ended their process); ms each: median 1.0, p90 2.0, p99 9.0, most 900, sum 90 s",
            "DARNER_PRELOAD_SCHEDULE: 3 early and 4 other pipelines of known time go first, longest first",
            "2026-12-09T10:00:00.000000Z  INFO darner: making 3 of 9",
        ]);
        assert_eq!((p.step, p.done, p.total, p.finished), (2, 3000, 62500, false));
        // the last line
        let p = after(&[LISTED_LINE, "making pipelines: 62500 of 62500, 900 s", "preload done in 15.3 min"]);
        assert!(p.finished);
        // a line ending in \r (a console on Windows) reads the same
        let p = after(&["making pipelines: 7 of 9, 3 s\r"]);
        assert_eq!((p.step, p.done, p.total), (2, 7, 9));
    }

    #[test]
    fn the_preloads_real_progress_line_is_parsed() {
        // The line `preload.rs` `Progress::line` prints, for its two steps' names.
        for (what, step) in [("translating shaders", 1), ("making pipelines", 2)] {
            let p = after(&[&crate::preload::progress_text(what, 41, 977, 12.4)]);
            assert_eq!((p.step, p.done, p.total), (step, 41, 977));
        }
    }

    #[test]
    fn the_record_says_where_the_preload_stood() {
        *lock(&PROGRESS) = after(&[LISTED_LINE, "making pipelines: 3000 of 62500, 95 s"]);
        let p = partial();
        assert_eq!((p.step, p.done, p.total, p.finished), (2, 3000, 62500, false));
        assert_eq!(p.decide(), crate::preload_resume::Resume::Open(Some(crate::preload_resume::Left { count: 59500, files: false })));
        *lock(&PROGRESS) = Progress::NEW;
    }

    #[test]
    fn the_window_says_how_far_and_how_long() {
        assert_eq!(grouped(83559), "83,559");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000000), "1,000,000");
        let now = Instant::now();
        let p = Progress::NEW;
        assert_eq!(lines(&p, now).0, "Getting started");
        let since = now.checked_sub(Duration::from_secs(600));
        let p = Progress { step: 2, done: 21000, total: 84000, since, ..Progress::NEW };
        let (step, count, _) = lines(&p, now);
        assert_eq!(step, "Step 2 of 2: Building pipelines");
        assert_eq!(count, "21,000 of 84,000 pipelines  (25 %)  about 30 min left");
        let p = Progress { step: 1, done: 812, total: 2410, ..Progress::NEW };
        assert_eq!(lines(&p, now), ("Step 1 of 2: Translating shaders".into(), "812 of 2,410 shaders  (33 %)".into(), String::new()));
        // too early to say
        let p = Progress { step: 2, done: 100, total: 84000, since: now.checked_sub(Duration::from_secs(2)), ..Progress::NEW };
        assert_eq!(lines(&p, now).1, "100 of 84,000 pipelines  (0 %)");
        let p = Progress { step: 1, ..Progress::NEW };
        assert_eq!(lines(&p, now).1, "Counting");
    }

    #[test]
    fn the_step_has_its_time_and_a_still_count_its_note() {
        assert_eq!(clock(5), "0:05");
        assert_eq!(clock(725), "12:05");
        assert_eq!(clock(3729), "1:02:09");
        let now = Instant::now();
        let ago = |s: u64| now.checked_sub(Duration::from_secs(s));
        let p = Progress { step: 2, total: 822, step_since: ago(125), changed: ago(30), activity: Activity::Building, ..Progress::NEW };
        let (step, count, activity) = lines(&p, now);
        assert_eq!(step, "Step 2 of 2: Building pipelines  (2:05 in this step)");
        assert_eq!(count, "0 of 822 pipelines  (0 %)");
        assert_eq!(activity, "Making pipelines. A slow one can take seconds.");
        let p = Progress { changed: ago(90), ..p };
        assert_eq!(activity_line(&p, now).unwrap(), "Still working: no new count for 90 s. Large pipelines take a while.");
        assert_eq!(activity_line(&Progress::NEW, now), None);
    }

    #[test]
    fn the_logs_name_has_its_time_and_five_are_kept() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_796_385_600), "20261204-120000");
        let dir = std::env::temp_dir().join(format!("darner-preload-ui-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..7 {
            std::fs::write(dir.join(format!("{LOG_PREFIX}2026120{i}-000000-1.log")), "x").unwrap();
        }
        std::fs::write(dir.join("play.log"), "kept").unwrap();
        let report = format!("{LOG_PREFIX}20261201-report.zip");
        std::fs::write(dir.join(&report), "saved report").unwrap();
        let path = log_path_in(&dir, 1_796_385_600, 42).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(path.file_name().unwrap(), "darner-preload-20261204-120000-42.log");
        // Four old preload logs, the play log and the report ZIP.
        assert_eq!(left.len(), 6, "{left:?}");
        assert!(left.contains(&report));
        assert!(left.contains(&"play.log".to_owned()));
        assert!(!left.contains(&format!("{LOG_PREFIX}20261202-000000-1.log")));
        assert!(left.contains(&format!("{LOG_PREFIX}20261206-000000-1.log")));
    }

    #[test]
    fn every_line_reaches_the_log_and_the_echo() {
        let path = std::env::temp_dir().join(format!("darner-preload-ui-test-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let file = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&path).unwrap());
        let text = "2026-12-09T10:00:00.000000Z  INFO darner: hello\nError: creating C:/cache/shaders\n\nCaused by:\n";
        let mut echoed = 0;
        read_lines(text.as_bytes(), Some(&file), |_| echoed += 1);
        drop(file);
        let log = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(echoed, 4);
        assert_eq!(log.lines().count(), 4);
        assert_eq!(log.matches("INFO darner: hello").count(), 1);
        assert_eq!(log.matches("Error: creating C:/cache/shaders").count(), 1);
    }
}

#[cfg(test)]
mod demo {
    use super::*;

    /// `DARNER_PRELOAD_DEMO=<seconds>`: the window with a count that moves, to look at it.
    #[test]
    #[ignore = "opens a window; run with DARNER_PRELOAD_DEMO"]
    fn the_window_for_a_look() {
        let Some(secs) = std::env::var("DARNER_PRELOAD_DEMO").ok().and_then(|v| v.parse::<u64>().ok()) else { return };
        ENDED.store(false, Ordering::Relaxed);
        *lock(&PROGRESS) = Progress {
            step: 2,
            done: 21000,
            total: 83559,
            since: Instant::now().checked_sub(Duration::from_secs(640)),
            activity: Activity::Building,
            ..Progress::NEW
        };
        std::thread::spawn(move || {
            for _ in 0..secs * 4 {
                std::thread::sleep(Duration::from_millis(250));
                lock(&PROGRESS).done += 40;
            }
            ENDED.store(true, Ordering::Relaxed);
        });
        window::show();
    }
}
