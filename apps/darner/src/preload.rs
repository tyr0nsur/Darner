//! `darner preload`: Darner's shader preloader. Before the game runs, every
//! shader of the pipelines earlier runs listed (`created-pipelines.bin` and
//! `created-shaders.bin` in the pipelines' folder) is translated into the
//! shader cache (step 1), then their host pipelines are made, each only for
//! its blob on disk, in processes of their own (step 2): a compiler that
//! crashes or hangs costs one pipeline, which is named in `warm-bad.txt` and
//! left out until the translator, the card or its driver changes. A run of the
//! game then loads what it creates from those blobs in milliseconds, instead
//! of compiling it while it is played or held at its menu (the base's own
//! preloader, now behind `DARNER_PORTED_HOLD=1`).
//!
//! What is done is kept: `warm-done.txt` names the pipelines made with what
//! each was made for (`darner_gpu::pipeline::preload::made_for`: the card, its
//! driver and the translations of the pipeline's own shaders), so a preload
//! stopped half way goes on from there, and one after an update makes again
//! only the pipelines whose shaders it translates otherwise.
//!
//! A start's preload (`preload::start`) is shown in Darner's preload window
//! (`preload_ui`), which reads the progress lines printed here; from a shell the
//! preload prints them in its console.
//! Its switches: `DARNER_PRELOAD_JOBS` (or `--jobs`), `DARNER_PRELOAD_EARLY_FIRST`
//! (`preload_scope`), `DARNER_PRELOAD_RESUME` (`preload_resume`),
//! `DARNER_PRELOAD_CONTROLS` and `DARNER_PRELOAD_LOAD` (`preload_gate`),
//! `DARNER_PRELOAD_SCHEDULE` (`schedule`), `DARNER_PRELOAD_USED_MIN`,
//! `DARNER_PRELOAD_FLUSH_S` and `DARNER_WARM_BAD=0`.

use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use darner_gpu::pipeline::preload as pipelines;

mod schedule;
pub(crate) mod start;

/// Pipelines a process makes before another takes its place: the compiler's
/// and the translations' memory goes with it. Each process costs about a
/// quarter of a second to start (the host device, the replacements, the
/// index), as long as 40 pipelines whose blobs are there take to pass.
const AT_ONCE: usize = 120;
/// A pipeline that takes longer is taken for one the compiler hangs on.
const LONGEST: Duration = Duration::from_secs(180);

/// As the runs count one that takes long.
const SLOW_MS: f64 = 1000.0;

/// Processes in a row that end before they begin a pipeline after which a
/// worker stops: they did not start for want of something the system has
/// (0xc0000142, the PC out of resources), and no pipeline is to blame.
const STARTS: u32 = 5;

/// Most passes of one preload over the pipelines a pass left unanswered.
const ROUNDS: usize = 5;

/// The fewest drawn pipelines an earlier run's list must hold for `preload` to make only
/// those (`DARNER_PRELOAD_USED_MIN`). A run that reached the world leaves 2,000 to 4,000;
/// one that ended at the menu or crashed at the start leaves a few, and making only those
/// left every other pipeline to be made while playing.
const USED_LIST_MIN: usize = 1000;

/// The files of the preload beside the list, in the pipelines' folder.
pub(crate) const DONE_FILE: &str = "warm-done.txt";
pub(crate) const BAD_FILE: &str = "warm-bad.txt";
pub(crate) const SLOW_FILE: &str = "slow-pipelines.txt";
/// The runs' list of the graphics pipelines draws asked for (`darner_gpu` `created.rs`).
const DRAWN_FILE: &str = "drawn-pipelines.txt";

/// What a worker does after a process of its own ended with `rest` left,
/// `ended` badly or not, and `at` the pipeline it had begun and not made.
#[derive(Debug, PartialEq)]
enum After {
    /// Nothing left, or it ended well.
    Done,
    /// The pipeline at this place in `rest` ended it: noted as bad, and
    /// the rest goes on after it.
    Blame(usize),
    /// It ended before it began one: no pipeline is noted, and it is tried
    /// again after a pause.
    Again,
}

fn after(rest: &[usize], ended: bool, at: Option<usize>) -> After {
    if !ended || rest.is_empty() {
        return After::Done;
    }
    at.and_then(|n| rest.iter().position(|&m| m == n)).map_or(After::Again, After::Blame)
}

/// Processes in a row that ended without a pipeline made, after one that made `made` and
/// ended between pipelines (`After::Again`): one that made progress is no failed start, and
/// the count begins again.
fn failed_in_a_row(before: u32, made: usize) -> u32 {
    if made > 0 { 0 } else { before + 1 }
}

/// The pause before the `tries`th start again: 2, 4, 8 … seconds, at most 30.
fn pause(tries: u32) -> Duration {
    Duration::from_secs((1u64 << tries.clamp(1, 5)).min(30))
}

/// The marks of `warm-done.txt` (`text`): lines `<made for> <key>`, where what a
/// pipeline was made for is `pipelines::made_for` (the card, its driver and its
/// shaders' translations). A pipeline is done when a mark names it with what it
/// is made for now; marks of other translations, cards or drivers count for nothing.
fn done_marks(text: &str) -> HashSet<(&str, &str)> {
    text.lines().filter_map(|line| line.split_once(' ').map(|(of, key)| (of, key.trim()))).collect()
}

/// The pipelines of `candidates` (numbers in the list) to make: those whose
/// key (`keys`) is not in `done`, each key once. Also how many were done
/// already and how many shared a key with an earlier one.
fn to_make(candidates: &[usize], keys: &[&str], done: &HashSet<&str>) -> (Vec<usize>, usize, usize) {
    let (mut seen, mut all, mut reused, mut twins) = (HashSet::new(), Vec::new(), 0, 0);
    for &n in candidates {
        let key = keys[n];
        if done.contains(key) {
            reused += 1;
        } else if !seen.insert(key) {
            twins += 1;
        } else {
            all.push(n);
        }
    }
    (all, reused, twins)
}

/// The keys `warm-bad.txt` (`text`) holds against `fingerprint`: a pipeline
/// that ended a process stays out until the translator, the card or its driver
/// changes, then it is tried again. Lines are `<key> fp=<fingerprint> <why>`,
/// or `<key> <why>` without one: those stay out whatever the fingerprint.
fn bad_keys<'a>(text: &'a str, fingerprint: &str) -> HashSet<&'a str> {
    let hex = |word: &str, len| word.len() == len && word.bytes().all(|b| b.is_ascii_hexdigit());
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let key = words.next()?;
            let recorded = words.next().and_then(|word| word.strip_prefix("fp=")).filter(|fp| hex(fp, 16));
            (hex(key, 32) && recorded.is_none_or(|fp| fp.eq_ignore_ascii_case(fingerprint))).then_some(key)
        })
        .collect()
}

fn used_list_min() -> usize {
    std::env::var("DARNER_PRELOAD_USED_MIN").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(USED_LIST_MIN)
}

fn used_list_has_pipelines(list: &str, at_least: usize) -> bool {
    list.lines().filter(|line| !line.trim().is_empty()).take(at_least.max(1)).count() >= at_least.max(1)
}

/// Whether earlier runs left enough drawn pipelines in `dir` for `preload` to select by
/// default ([`USED_LIST_MIN`]). A missing list is normal before the first run; other read
/// errors are not silently turned into an expensive all-pipeline preload.
pub(crate) fn used_pipelines_recorded(dir: &Path) -> Result<bool> {
    let file = dir.join(DRAWN_FILE);
    match std::fs::read_to_string(&file) {
        Ok(list) => Ok(used_list_has_pipelines(&list, used_list_min())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("reading {}", file.display())),
    }
}

/// `--used` and `--all` as given, and whether a list of used pipelines exists:
/// only those used when asked for, or by default once a list exists.
fn preload_used(requested: bool, all: bool, recorded: bool) -> bool {
    !all && (requested || recorded)
}

/// Whether the progress line for `n` finished is due: the first one, then after two
/// seconds or a hundredth of `total` (at least one) since the last line printed, whichever
/// comes first.
fn progress_due(n: usize, last_n: usize, total: usize, since_last: Duration) -> bool {
    n > last_n && (last_n == 0 || since_last >= Duration::from_secs(2) || n - last_n >= (total / 100).max(1))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A step's progress line, `<what>: <n> of <total>, <s> s`; the start's preload window
/// (`preload_ui`) reads it.
pub(crate) fn progress_text(what: &str, n: usize, total: usize, secs: f64) -> String {
    format!("{what}: {n} of {total}, {secs:.0} s")
}

/// The progress lines of a step, across its threads, and the resume record kept with them.
struct Progress<'a> {
    began: Instant,
    step: u8,
    what: &'static str,
    total: usize,
    /// The count and the time (ms since `began`) of the last line.
    last: Mutex<(usize, u64)>,
    mark: Option<&'a Path>,
}

impl<'a> Progress<'a> {
    fn new(began: Instant, step: u8, what: &'static str, total: usize, mark: Option<&'a Path>) -> Self {
        Self { began, step, what, total, last: Mutex::new((0, 0)), mark }
    }

    /// Prints the line for `n` done if it is due, and keeps where the preload is.
    fn line(&self, n: usize) {
        let now = self.began.elapsed();
        let mut last = lock(&self.last);
        let since = now.saturating_sub(Duration::from_millis(last.1));
        if progress_due(n, last.0, self.total, since) {
            *last = (n, now.as_millis() as u64);
            drop(last);
            println!("{}", progress_text(self.what, n, self.total, now.as_secs_f64()));
            self.keep(n, false);
        }
    }

    /// `DARNER_PRELOAD_RESUME=1`: the record beside the mark says where the preload is.
    fn keep(&self, done: usize, finished: bool) {
        let Some(mark) = self.mark.filter(|_| crate::preload_resume::on()) else { return };
        let partial = crate::preload_resume::Partial { step: self.step, done: done as u64, total: self.total as u64, finished };
        if let Err(e) = crate::preload_resume::write(mark, &partial) {
            println!("DARNER_PRELOAD_RESUME: could not write {}: {e}", crate::preload_resume::path_for(mark).display());
        }
    }
}

/// What a preload does, said before it begins.
fn explain() {
    println!();
    for key in ["preload.explain.1", "preload.explain.2", "preload.explain.3", "preload.explain.4"] {
        println!("{}", darner_core::i18n::text(key));
    }
    println!();
}

/// `darner preload [EXE] [--jobs N] [--used | --all]`: the whole preload, for the title at
/// `exe` (its settings may name the pipelines' folder). `record`: the start asked for it
/// (`preload::start`), and its mark is written when it ends whole; otherwise the mark is
/// written for a preload of every pipeline (`--all`, or no list of used ones).
pub(crate) fn run(exe: Option<&Path>, jobs: Option<usize>, used: bool, all: bool, record: bool) -> Result<()> {
    let began = Instant::now();
    if let Some(settings) = exe.and_then(crate::run::settings_file) {
        crate::run::preload_menu_choices(&settings);
    }
    let dir = crate::run::pipelines_for(exe)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let jobs = jobs.or_else(|| std::env::var("DARNER_PRELOAD_JOBS").ok()?.trim().parse().ok()).filter(|&n| n > 0);
    if let Some(n) = jobs {
        println!("Preloading on {n} threads at a time (DARNER_PRELOAD_JOBS / --jobs).");
    }
    explain();
    // DARNER_PRELOAD_CONTROLS=1: limit and pause arrive on stdin.
    crate::preload_gate::start();
    let recorded = used_pipelines_recorded(&dir)?;
    let used = preload_used(used, all, recorded);
    println!(
        "Pipelines to preload: {}",
        if used {
            "only those earlier runs drew with, and every compute pipeline (--all preloads every listed one)"
        } else if recorded {
            "every listed pipeline (--all)"
        } else {
            "every listed pipeline (no earlier run left a list of enough drawn ones)"
        }
    );
    let mark = (record || !used).then(start::mark).flatten();
    // The pipelines' and translations' folders of a run, and its replacement shaders.
    pipelines::begin(dir.clone());
    let cfg = darner_core::Config::load()?;
    darner_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?, dir.clone());
    darner_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    let entries = pipelines::entries(&dir).with_context(|| format!("reading the list of pipelines in {}", dir.display()))?;
    if entries.is_empty() {
        println!("{}", darner_core::i18n::text("preload.nothing"));
    } else {
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        // Step 1: every listed shader into the shader cache, on every core by default.
        let threads = jobs.unwrap_or(cores);
        Progress::new(began, 1, "translating shaders", 0, mark.as_deref()).keep(0, false);
        // (The step's total is known with its first count.)
        let progress = std::sync::OnceLock::new();
        let (failed, made) = pipelines::translate(&dir, threads, crate::preload_gate::wait_turn, |n, of| {
            progress.get_or_init(|| Progress::new(began, 1, "translating shaders", of, mark.as_deref())).line(n);
        })
        .with_context(|| format!("translating the shaders listed in {}", dir.display()))?;
        println!(
            "{} shaders translated in {:.0} s ({failed} do not translate)",
            progress.get().map_or(0, |p| p.total),
            began.elapsed().as_secs_f64()
        );
        // Step 2: the pipelines, in processes of their own.
        make_pipelines(&dir, &entries, &made, used, jobs.unwrap_or(cores).max(1), began, mark.as_deref())?;
    }
    println!("preload done in {:.1} min", began.elapsed().as_secs_f64() / 60.0);
    if let Some(mark) = &mark {
        crate::preload_resume::clear(mark);
        // The first play session can supply the list for the next start.
        if !entries.is_empty() {
            start::write_mark(mark);
        }
    }
    Ok(())
}

/// Step 2: the pipelines of `entries` to make (only those used with `used`),
/// on `jobs` worker threads, each of which has child processes make
/// [`AT_ONCE`] at a time, in up to [`ROUNDS`] passes.
fn make_pipelines(dir: &Path, entries: &[pipelines::Entry], made: &pipelines::Made, used: bool, jobs: usize, began: Instant, mark: Option<&Path>) -> Result<()> {
    let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
    // The host device is made here: the fingerprint names the card and driver.
    let fingerprint = pipelines::fingerprint();
    let done_file = dir.join(DONE_FILE);
    let bad_file = dir.join(BAD_FILE);
    let listed = std::fs::read_to_string(&done_file).unwrap_or_default();
    let marks = done_marks(&listed);
    // What each pipeline is made for now: a build whose translations give the same
    // keeps the marks of the one before (2026-12-10: an edit of the translator's
    // sources that changed no translation had every pipeline remade).
    let base = pipelines::made_for_base();
    let made_for: Vec<Option<String>> = entries.iter().map(|e| pipelines::made_for(&base, &e.shaders, made)).collect();
    let done: HashSet<&str> = (0..entries.len())
        // (Or marked under this translator's whole fingerprint, as preloads before these
        // marks wrote them: what they made stands.)
        .filter(|&n| {
            marks.contains(&(fingerprint.as_str(), keys[n])) || made_for[n].as_deref().is_some_and(|m| marks.contains(&(m, keys[n])))
        })
        .map(|n| keys[n])
        .collect();
    // `DARNER_WARM_BAD=0`: those that ended a process are tried again too.
    let listed_bad = if std::env::var_os("DARNER_WARM_BAD").is_some_and(|v| v == "0") {
        String::new()
    } else {
        std::fs::read_to_string(&bad_file).unwrap_or_default()
    };
    let bad = bad_keys(&listed_bad, &fingerprint);
    let drawn = std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap_or_default();
    let drawn: HashSet<&str> = drawn.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let early = |n: usize| entries[n].compute || drawn.contains(keys[n]);
    let unstored = entries.iter().filter(|e| !e.stored).count();
    // Those earlier runs used first, the others after them, each in the list's order.
    let mut candidates: Vec<usize> =
        (0..entries.len()).filter(|&n| entries[n].stored && !bad.contains(keys[n]) && (!used || early(n))).collect();
    candidates.sort_by_key(|&n| !early(n));
    let slow_text = std::fs::read_to_string(dir.join(SLOW_FILE)).unwrap_or_default();
    let mut known_slow = 0;
    if schedule::on() {
        // `DARNER_PRELOAD_SCHEDULE=1`: within the early ones and within the rest, the pipelines
        // an earlier pass found slow go first, the longest first.
        let ms = schedule::recorded_ms(&slow_text);
        let split = candidates.partition_point(|&n| early(n));
        let (head, tail) = candidates.split_at_mut(split);
        let (a, b) = (schedule::slow_first(head, |&n| ms.get(keys[n]).copied()), schedule::slow_first(tail, |&n| ms.get(keys[n]).copied()));
        println!("DARNER_PRELOAD_SCHEDULE: {a} early and {b} other pipelines of known time go first, longest first");
        known_slow = a + b;
    }
    let (mut todo, reused, twins) = to_make(&candidates, &keys, &done);
    if schedule::on() {
        // The slow ones the marks left: they are first in `todo` as they were in `candidates`.
        let ms = schedule::recorded_ms(&slow_text);
        known_slow = todo.iter().take_while(|&&n| ms.contains_key(keys[n])).count().min(known_slow);
    }
    println!(
        "{} pipelines listed, {} to preload ({unstored} without a stored shader); \
         {reused} made before ({fingerprint}), {twins} the same as another, {} bad; {} to make, {jobs} processes",
        entries.len(),
        candidates.len(),
        bad.len(),
        todo.len(),
    );
    let total = todo.len();
    let progress = Progress::new(began, 2, "making pipelines", total, mark);
    progress.keep(0, false);
    let state = Mutex::new((Vec::<f64>::new(), 0usize, 0usize));
    let done_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&done_file)?);
    let slow_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(dir.join(SLOW_FILE))?);
    let bad_out = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(&bad_file)?);
    let exe = std::env::current_exe().context("this program's own path")?;
    // Rounds: a pass leaves out the pipelines of a process that ended before it answered for
    // all of them (or never started); those go round again here, until every one is answered
    // (made, refused, or named in warm-bad.txt) or a round answers none.
    for round in 1..=ROUNDS {
        let chunks = if schedule::on() && round == 1 {
            schedule::chunks(todo.len(), known_slow, schedule::SLOW_CHUNK, AT_ONCE)
        } else {
            schedule::chunks(todo.len(), 0, AT_ONCE, AT_ONCE)
        };
        let queue = schedule::Queue::new(chunks);
        let slots = AtomicUsize::new(0);
        let answered = Mutex::new(HashSet::<usize>::new());
        let threads = jobs.min(todo.len().div_ceil(AT_ONCE)).max(1);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let slot = slots.fetch_add(1, Ordering::Relaxed);
                    // Parked here while paused or over the preload's limit (off unless
                    // DARNER_PRELOAD_CONTROLS=1): no chunk is taken and no child started, so
                    // the silent-child watchdog has nothing to time.
                    'chunks: while let Some(range) = {
                        crate::preload_gate::wait_turn(slot, threads);
                        queue.take()
                    } {
                        let mut rest = &todo[range];
                        let mut failed_starts = 0;
                        while !rest.is_empty() {
                            // Marked done only once the process ended well: its blobs are written.
                            let mut made_keys = Vec::new();
                            let (made, ended, at) = child(&exe, dir, rest, |n, ms, there| {
                                if ms >= SLOW_MS {
                                    let _ = writeln!(lock(&slow_out), "{} {ms:.0}", keys[n]);
                                }
                                lock(&answered).insert(n);
                                let mut state = lock(&state);
                                state.0.push(ms);
                                state.1 += usize::from(!there);
                                let count = state.0.len();
                                drop(state);
                                progress.line(count);
                                // One with no host pipeline (left out, or refused) is not
                                // done, so that a preload with other switches still makes it.
                                if there {
                                    made_keys.push(n);
                                }
                            });
                            if ended.is_none() {
                                let mut out = lock(&done_out);
                                for n in made_keys {
                                    if let Some(of) = &made_for[n] {
                                        let _ = writeln!(out, "{of} {}", keys[n]);
                                    }
                                }
                            }
                            rest = &rest[made.min(rest.len())..];
                            match after(rest, ended.is_some(), at) {
                                After::Done => break,
                                After::Blame(i) => {
                                    let n = rest[i];
                                    let why = ended.unwrap_or_default();
                                    println!("pipeline {n} {}: {why}", keys[n]);
                                    let _ = writeln!(lock(&bad_out), "{} fp={fingerprint} {why}", keys[n]);
                                    lock(&answered).insert(n);
                                    lock(&state).2 += 1;
                                    rest = &rest[i + 1..];
                                    failed_starts = 0;
                                }
                                After::Again => {
                                    failed_starts = failed_in_a_row(failed_starts, made);
                                    if failed_starts == 0 {
                                        continue;
                                    }
                                    let why = ended.unwrap_or_default();
                                    if failed_starts >= STARTS {
                                        println!(
                                            "a process to make pipelines ended {STARTS} times before it began one ({why}): this worker stops for this round"
                                        );
                                        break 'chunks;
                                    }
                                    let delay = pause(failed_starts);
                                    println!("a process to make pipelines ended before it began one ({why}); again in {} s", delay.as_secs());
                                    std::thread::sleep(delay);
                                }
                            }
                        }
                    }
                });
            }
        });
        let answered = answered.into_inner().unwrap_or_else(|e| e.into_inner());
        let before = todo.len();
        todo.retain(|n| !answered.contains(n));
        if todo.is_empty() {
            if round > 1 {
                println!("every pipeline to make answered after {round} rounds");
            }
            break;
        }
        if todo.len() == before || round == ROUNDS {
            break;
        }
        println!("{} pipelines were not made (their processes ended early); making them again, round {} of {ROUNDS}", todo.len(), round + 1);
    }
    let (mut times, refused, crashed) = state.into_inner().unwrap_or_else(|e| e.into_inner());
    times.sort_by(f64::total_cmp);
    let at = |q: f64| times.get((times.len() as f64 * q) as usize).copied().unwrap_or(0.0);
    println!(
        "{} made in {:.0} s ({refused} have no host pipeline, {crashed} ended their process); ms each: median {:.1}, p90 {:.1}, p99 {:.1}, most {:.0}, sum {:.0} s",
        times.len(),
        began.elapsed().as_secs_f64(),
        at(0.5),
        at(0.9),
        at(0.99),
        times.last().copied().unwrap_or(0.0),
        times.iter().sum::<f64>() / 1e3
    );
    anyhow::ensure!(
        todo.is_empty(),
        "{} pipelines received no worker result; preload is incomplete and the next pass can retry them",
        todo.len()
    );
    Ok(())
}

/// Has a process make `these`; how many it made, how it ended if not well,
/// and the one it had begun and not made (none: it ended between them, or
/// before it began any).
fn child(exe: &Path, dir: &Path, these: &[usize], each: impl FnMut(usize, f64, bool)) -> (usize, Option<String>, Option<usize>) {
    let list: Vec<String> = these.iter().map(usize::to_string).collect();
    let mut command = Command::new(exe);
    command.arg("preload").arg("--dir").arg(dir).args(["--these", &list.join(",")]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const IDLE_PRIORITY_CLASS: u32 = 0x40;
        command.creation_flags(IDLE_PRIORITY_CLASS);
    }
    run_child(command, these.len(), LONGEST, each)
}

/// Waits until the output reader finishes or the child goes silent for `longest`.
fn watchdog_hung(heard: &Mutex<Instant>, over: &AtomicBool, tick: Duration, longest: Duration) -> bool {
    loop {
        std::thread::park_timeout(tick);
        if over.load(Ordering::Acquire) {
            return false;
        }
        if lock(heard).elapsed() > longest {
            return true;
        }
    }
}

/// Runs a child that prints `at <n>` before each pipeline and `made <n> <ms> <0|1>` after,
/// killed when it says nothing for `longest`.
fn run_child(mut command: Command, count: usize, longest: Duration, mut each: impl FnMut(usize, f64, bool)) -> (usize, Option<String>, Option<usize>) {
    let spawned = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut process = match spawned {
        Ok(process) => process,
        Err(e) => return (0, Some(format!("not started: {e}")), None),
    };
    let Some(out) = process.stdout.take() else {
        let _ = process.kill();
        return (0, Some("no output from the process".into()), None);
    };
    let process = Mutex::new(process);
    let (heard, over) = (Mutex::new(Instant::now()), AtomicBool::new(false));
    let hung = AtomicBool::new(false);
    let mut made = 0;
    let mut at = None;
    std::thread::scope(|s| {
        let watchdog = s.spawn(|| {
            if watchdog_hung(&heard, &over, Duration::from_millis(500), longest) {
                hung.store(true, Ordering::Relaxed);
                let _ = lock(&process).kill();
            }
        });
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            *lock(&heard) = Instant::now();
            let mut words = line.split(' ');
            let word = words.next();
            if word == Some("at") {
                at = words.next().and_then(|n| n.parse::<usize>().ok());
            } else if word == Some("made")
                && let (Some(n), Some(ms), Some(there)) = (words.next(), words.next(), words.next())
                && let (Ok(n), Ok(ms)) = (n.parse(), ms.parse())
            {
                made += 1;
                at = None;
                each(n, ms, there == "1");
            }
        }
        over.store(true, Ordering::Release);
        watchdog.thread().unpark();
    });
    let status = lock(&process).wait();
    if status.as_ref().is_ok_and(|s| s.success()) {
        let incomplete = (made != count).then(|| format!("exited successfully after answering {made} of {count} pipelines"));
        return (made, incomplete, None);
    }
    let why = if hung.load(Ordering::Relaxed) {
        format!("hung for {} s", longest.as_secs())
    } else {
        status.map_or_else(|e| e.to_string(), |s| format!("{s}"))
    };
    (made, Some(why), at)
}

/// The exit code of a child whose blobs were not all written in time
/// (`DARNER_PRELOAD_FLUSH_S`): what it made is not marked done.
const UNWRITTEN: i32 = 3;

/// What such a process does: `darner preload --dir <pipelines> --these <n,...>`.
pub(crate) fn child_process(dir: &Path, these: &str) -> Result<()> {
    let these: Vec<usize> = these.split(',').map(|n| n.trim().parse().context("--these")).collect::<Result<_>>()?;
    pipelines::begin(dir.to_path_buf());
    let cfg = darner_core::Config::load()?;
    darner_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?, dir.to_path_buf());
    darner_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    let mut out = std::io::stdout();
    pipelines::make(dir, &these, |n, came| {
        let told = match came {
            None => writeln!(out, "at {n}"),
            Some((ms, there)) => writeln!(out, "made {n} {ms:.2} {}", u8::from(there)),
        };
        if told.and_then(|()| out.flush()).is_err() {
            // Whoever asked is gone.
            std::process::exit(1);
        }
    })
    .with_context(|| format!("making pipelines of the list in {}", dir.display()))?;
    let unwritten = pipelines::finish();
    let _ = out.flush();
    // Without what a run's end does (nothing to save, the host's threads).
    std::process::exit(if unwritten == 0 { 0 } else { UNWRITTEN })
}

/// The pipelines' folder a child is given, `darner preload --dir`.
pub(crate) fn child_dir(dir: Option<PathBuf>) -> Result<PathBuf> {
    dir.context("--these needs --dir")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_that_ended_is_blamed_on_the_pipeline_it_had_begun() {
        assert_eq!(after(&[], true, Some(3)), After::Done);
        assert_eq!(after(&[3, 4], false, Some(3)), After::Done);
        assert_eq!(after(&[3, 4, 5], true, Some(4)), After::Blame(1));
        assert_eq!(after(&[3, 4, 5], true, None), After::Again);
        assert_eq!(after(&[3, 4, 5], true, Some(9)), After::Again);
    }

    #[test]
    fn failed_starts_count_until_one_makes_progress_and_pauses_grow_to_30_s() {
        assert_eq!(failed_in_a_row(0, 0), 1);
        assert_eq!(failed_in_a_row(3, 0), 4);
        assert_eq!(failed_in_a_row(3, 2), 0);
        assert_eq!(pause(1), Duration::from_secs(2));
        assert_eq!(pause(2), Duration::from_secs(4));
        assert_eq!(pause(4), Duration::from_secs(16));
        assert_eq!(pause(5), Duration::from_secs(30));
        assert_eq!(pause(9), Duration::from_secs(30));
    }

    #[test]
    fn done_marks_name_a_key_with_what_it_was_made_for() {
        let text = "aaaaaaaaaaaaaaaa k1\nbbbbbbbbbbbbbbbb k2\naaaaaaaaaaaaaaaa k3 \nnot a mark\n";
        let marks = done_marks(text);
        assert!(marks.contains(&("aaaaaaaaaaaaaaaa", "k1")) && marks.contains(&("aaaaaaaaaaaaaaaa", "k3")));
        assert!(marks.contains(&("bbbbbbbbbbbbbbbb", "k2")));
        assert!(!marks.contains(&("aaaaaaaaaaaaaaaa", "k2")));
    }

    #[test]
    fn to_make_skips_done_and_twins_in_order() {
        let keys = ["a", "b", "a", "c", "d"];
        let done = HashSet::from(["c"]);
        assert_eq!(to_make(&[4, 0, 1, 2, 3], &keys, &done), (vec![4, 0, 1], 1, 1));
    }

    /// A pipeline that ended a process stays out under the fingerprint it did
    /// so under, and is tried again under another; lines without one stay out
    /// whatever the fingerprint.
    #[test]
    fn the_quarantine_follows_the_fingerprint_and_keeps_older_lines() {
        let [current, stale, legacy] = ['1', '2', '3'].map(|c| c.to_string().repeat(32));
        let fp = "1234567890abcdef";
        let other = "ffffffffffffffff";
        let listed = format!("# not a key\n\n{current} fp={fp} timed out\n{stale} fp={other} ended the process\n{legacy} timed out\n");
        assert_eq!(bad_keys(&listed, fp), HashSet::from([current.as_str(), legacy.as_str()]));
        assert_eq!(bad_keys(&listed, other), HashSet::from([stale.as_str(), legacy.as_str()]));
        // A fingerprint is compared without case; a word that is not one is a reason.
        assert!(bad_keys(&format!("{current} fp=1234567890ABCDEF x"), fp).contains(current.as_str()));
        assert!(bad_keys(&format!("{current} fp=nothex x"), other).contains(current.as_str()));
    }

    #[test]
    fn preload_prefers_used_pipelines_once_a_list_exists() {
        assert!(!preload_used(false, false, false));
        assert!(preload_used(false, false, true));
        assert!(preload_used(true, false, false));
        assert!(!preload_used(false, true, true));
        assert!(!preload_used(true, true, true));
    }

    #[test]
    fn a_used_list_counts_only_when_it_holds_enough_pipelines() {
        assert!(!used_list_has_pipelines("", 1));
        assert!(!used_list_has_pipelines("a\n\n  \nb\n", 3));
        assert!(used_list_has_pipelines("a\n\n  \nb\nc", 3));
        // At least one, whatever the minimum says.
        assert!(!used_list_has_pipelines("\n", 0));
        assert!(used_list_has_pipelines("a", 0));
    }

    #[test]
    fn a_progress_line_is_due_by_time_or_by_a_hundredth_whichever_comes_first() {
        let (quick, slow) = (Duration::from_millis(100), Duration::from_secs(2));
        // the first one at once
        assert!(progress_due(1, 0, 5000, Duration::ZERO));
        // nothing new: nothing to say
        assert!(!progress_due(10, 10, 5000, slow));
        // 5000 pipelines: a hundredth is 50
        assert!(!progress_due(59, 10, 5000, quick));
        assert!(progress_due(60, 10, 5000, quick));
        // or two seconds, even for one pipeline
        assert!(!progress_due(11, 10, 5000, Duration::from_millis(1999)));
        assert!(progress_due(11, 10, 5000, slow));
        // a short list: every pipeline
        assert!(progress_due(4, 3, 40, Duration::ZERO));
    }

    #[test]
    fn the_child_protocol_counts_what_was_made_and_names_the_one_begun() {
        // A shell stands in for a child: it says two pipelines and begins a third, then fails.
        #[cfg(windows)]
        let command = {
            let mut c = Command::new("cmd");
            c.args(["/C", "echo at 4& echo made 4 12.5 1& echo noise& echo at 5& echo made 5 1500 0& echo at 6& exit 7"]);
            c
        };
        #[cfg(not(windows))]
        let command = {
            let mut c = Command::new("sh");
            c.args(["-c", "echo at 4; echo made 4 12.5 1; echo noise; echo at 5; echo made 5 1500 0; echo at 6; exit 7"]);
            c
        };
        let mut seen = Vec::new();
        let (made, why, at) = run_child(command, 3, Duration::from_secs(30), |n, ms, there| seen.push((n, ms, there)));
        assert_eq!(seen, [(4, 12.5, true), (5, 1500.0, false)]);
        assert_eq!(made, 2);
        assert!(why.is_some());
        assert_eq!(at, Some(6));
        assert_eq!(after(&[6], why.is_some(), at), After::Blame(0));
    }

    #[test]
    fn a_successful_exit_without_every_answer_leaves_work_to_retry() {
        #[cfg(windows)]
        let command = {
            let mut c = Command::new("cmd");
            c.args(["/d", "/c", "echo made 4 12.5 0"]);
            c
        };
        #[cfg(not(windows))]
        let command = {
            let mut c = Command::new("sh");
            c.args(["-c", "echo made 4 12.5 0"]);
            c
        };
        let mut seen = Vec::new();
        let (made, why, at) = run_child(command, 2, Duration::from_secs(5), |n, _, _| seen.push(n));
        assert_eq!(seen, [4]);
        assert_eq!(made, 1);
        assert!(why.as_deref().is_some_and(|s| s.contains("1 of 2")));
        assert_eq!(after(&[5], why.is_some(), at), After::Again);
    }

    #[test]
    fn a_child_that_cannot_start_is_said_so() {
        let (made, why, at) = run_child(Command::new("darner-test-missing-preload-child-5e1d.exe"), 1, Duration::from_secs(5), |_, _, _| {});
        assert_eq!((made, at), (0, None));
        assert!(why.unwrap().starts_with("not started: "));
    }

    #[test]
    fn a_silent_child_is_killed_by_the_watchdog() {
        #[cfg(windows)]
        let command = {
            let mut c = Command::new("powershell");
            c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 20"]);
            c
        };
        #[cfg(not(windows))]
        let command = {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 20"]);
            c
        };
        let began = Instant::now();
        let (made, why, at) = run_child(command, 1, Duration::from_secs(2), |_, _, _| {});
        assert!(began.elapsed() < Duration::from_secs(15));
        assert_eq!((made, at), (0, None));
        assert_eq!(why.as_deref(), Some("hung for 2 s"));
    }
}
