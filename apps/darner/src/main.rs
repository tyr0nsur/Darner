//! `darner`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod advisor;
mod agility;
mod bare_start;
mod bundled_shaders;
mod census;
mod copyback;
mod display_rows;
mod header;
mod heap_offer;
mod heap_events;
mod hooks;
mod host_name;
mod hud_virtual;
mod inspect;
mod mips;
mod mods;
mod native_1440p;
#[cfg(windows)]
mod nvprofile;
mod picture;
mod play_log;
mod pieces;
mod preload;
mod preload_gate;
#[cfg(windows)]
mod preload_ui;
mod profile_pick;
mod preload_resume;
mod preload_scope;
mod record_guard;
mod run;
mod sdk_offer;
mod shader;
mod subrender;
mod translate;
mod update_check;
mod ziplogs;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc v3 (3.3.2, as the `mimalloc` crate
/// bundles it with its default features), whose per-thread heaps keep the
/// translation workers and the recording threads from queueing on the
/// system heap's locks. It replaces no `malloc`: only what goes through
/// Rust's global allocator comes from mimalloc (ours, and the blocks
/// `XMemAllocDefault` takes with `std::alloc::alloc`), while the title's
/// CRT `malloc`, `XMemVirtualAlloc`, the graphics runtime and the driver
/// keep the system's heaps and `VirtualAlloc`, and no block is freed by an
/// allocator other than its own. Its memory comes from `VirtualAlloc` with
/// no fixed address, only a hint from 2 TiB up that falls back to an
/// address the OS picks when that range is taken, so its blocks normally
/// lie above 2^40 as the system heap's do: the same exposure, not a
/// guarantee. Freed pages are scheduled for decommit once
/// `MIMALLOC_PURGE_DELAY` (1000 ms by default) has passed, and that expiry
/// is checked while the allocator runs or collects, so idle time alone
/// does not promise the memory back.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// In diagnostics builds every block of ours is counted on its way to
/// mimalloc (`darner_gpu` `copystat`'s memory lines). Only this binary's own
/// `diagnostics` feature selects it: other binaries and the tests, and a
/// build that turns on just `darner-gpu/diagnostics` (feature unification
/// included), leave their allocator uncounted and those counters at zero.
#[cfg(feature = "diagnostics")]
#[global_allocator]
static HEAP: darner_gpu::Counting<mimalloc::MiMalloc> = darner_gpu::Counting(mimalloc::MiMalloc);

#[derive(Parser)]
#[command(
    name = "darner",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
struct Cli {
    /// Display language (e.g. en, de, fr, es, pl, pt-BR, ru, tr, zh-CN, zh-TW, auto).
    #[arg(long, global = true, value_name = "TAG")]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`DARNER_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`DARNER_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<std::num::NonZeroUsize>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory). Without
        /// it, the one chosen in the settings menu, else Series X.
        #[arg(long, value_enum)]
        console: Option<Console>,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB", value_parser = parse_budget_mb)]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB", value_parser = parse_budget_mb)]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`DARNER_GAME_DIR`,
    /// `DARNER_CACHE_DIR`, `DARNER_DATA_DIR`) and check them.
    Config,
    /// Bundle the latest logs and settings into a ZIP. Review it for personal information before sharing.
    ZipLogs,
    /// Show the choice of who plays for the profiles of a data folder (`<data>\<title id>`),
    /// without starting a game: prints the profile chosen. For trying the screen.
    #[command(hide = true)]
    Profiles { data: PathBuf },
    /// Preload shaders: translate every shader earlier runs listed and build their pipelines
    /// ahead of the game, so it loads them instead of making them while it is played.
    Preload {
        /// The title's executable (use its pipeline folder and preload settings). Without it,
        /// `DARNER_PIPELINE_CACHE_DIR`, else the cache's `pipelines`.
        exe: Option<PathBuf>,
        /// Worker threads and processes (default: each step's own; `DARNER_PRELOAD_JOBS`).
        #[arg(long)]
        jobs: Option<std::num::NonZeroUsize>,
        /// Only the pipelines earlier runs drew with, and every compute pipeline.
        #[arg(long, conflicts_with = "all")]
        used: bool,
        /// Every listed pipeline.
        #[arg(long)]
        all: bool,
        /// Write the mark of a finished preload whatever the scope (the start's own preload).
        #[arg(long, hide = true)]
        record: bool,
        /// A child process: the list's numbers of the pipelines it makes.
        #[arg(long, hide = true, requires = "dir", conflicts_with_all = ["exe", "used", "all", "record"])]
        these: Option<String>,
        /// A child process: the pipelines' folder.
        #[arg(long, hide = true, requires = "these")]
        dir: Option<PathBuf>,
    },
    /// Delete the shaders and pipelines made so far (the next start makes them again).
    ClearShaders {
        /// The title's executable (its settings may name the pipelines' folder).
        exe: Option<PathBuf>,
    },
    /// Fetch NVIDIA's DLSS, DLSS frame generation and Streamline files from NVIDIA's GitHub
    /// (about 70 MB, signatures checked) to where darner looks for them
    /// (`<Darner folder>\nvidia-sdk`).
    GetDlss,
    /// Fetch AMD's FSR upscaling and frame generation files from AMD's GitHub (about 85 MB,
    /// checked against the tested copies) to where darner looks for them
    /// (`<Darner folder>\amd-fidelityfx`).
    GetFsr,
    /// Inspect or set NVIDIA's shader heap (driver setting `0x001ABC0F`) to
    /// 1024 or 2048 MiB to prevent `0x887A0005` Device Lost crashes.
    #[cfg(windows)]
    NvProfile {
        /// Set the shader heap to 1024 or 2048 MiB (requires Administrator).
        #[arg(long, value_name = "MB")]
        mb: Option<u32>,
        /// Remove the "Darner (shader heap)" profile (requires Administrator).
        #[arg(long, conflicts_with_all = ["mb", "exes"])]
        remove: bool,
        /// Extra executables to check by name or full path; --mb installs by basename.
        #[arg(long = "exe", value_name = "EXE")]
        exes: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

const MAX_BUDGET_MB: u64 = 1_048_576;

fn parse_budget_mb(value: &str) -> Result<u64, String> {
    let mb = value
        .parse::<u64>()
        .map_err(|_| format!("budget must be a positive integer in MB (1..={MAX_BUDGET_MB})"))?;
    if (1..=MAX_BUDGET_MB).contains(&mb) {
        Ok(mb)
    } else {
        Err(format!(
            "budget must be a positive integer in MB (1..={MAX_BUDGET_MB})"
        ))
    }
}

// Windows termination may bypass LLVM's normal exit handler. Dump once
// during training. The normal release does not link the profiler.
#[cfg(darner_profile_train)]
fn training_snapshot() -> Result<()> {
    unsafe extern "C" {
        fn __llvm_profile_dump() -> i32;
    }
    // SAFETY: compiler-rt supplies this function in profile-generate builds.
    anyhow::ensure!(unsafe { __llvm_profile_dump() } == 0, "LLVM profile write failed");
    Ok(())
}

fn main() -> Result<()> {
    #[cfg(darner_profile_train)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--profile-self-test")) {
        return training_snapshot();
    }
    // Started with nothing after its name (a double click): the game (`bare_start`).
    let given: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let bare = starts_bare(&given);
    let args = if bare {
        match bare_start::play_args(&given[0]) {
            Ok(args) => args,
            Err(text) => {
                bare_start::say_and_hold(&text);
                std::process::exit(1);
            }
        }
    } else {
        given
    };
    let result = start(args, bare);
    if bare && let Err(e) = &result {
        bare_start::say_and_hold(&format!("{e:?}"));
    }
    result
}

/// Whether `given` (the program's name first) is a start with nothing to do but play: nothing
/// after the name, or only the old builds' `--preload` (kept in Steam shortcuts' launch
/// options, it otherwise stopped the start with "unexpected argument"; the game makes its
/// pipelines as it goes, and `preload` is the command that makes them first).
fn starts_bare(given: &[std::ffi::OsString]) -> bool {
    match given {
        [_] => true,
        [_, only] => only == "--preload",
        _ => false,
    }
}

/// The program's work for the command line `args` (the program's name first).
fn start(args: Vec<std::ffi::OsString>, bare: bool) -> Result<()> {
    // The folders picked in F1 (Tools) into the environment, and their files moved the first
    // start after a pick (`darner_core::folders`), before anything reads them or starts a thread.
    // Not for help, nor for F1's log zip, which runs beside the game and must move nothing.
    let asks_help = args.iter().skip(1).any(|a| matches!(a.to_str(), Some("-h" | "--help" | "-V" | "--version" | "help" | "zip-logs")));
    // SAFETY: no other thread yet.
    let folder_lines = if asks_help { Vec::new() } else { unsafe { darner_core::folders::apply() } };
    // A game run's console output also goes to logs\darner-play-*.log (SAFETY: no other thread yet).
    // Every way a game run is asked for: `run` first, or after options (`darner --lang de run ...`).
    let is_run = args.get(1).is_some_and(|a| a == "run")
        || Cli::try_parse_from(args.iter()).is_ok_and(|cli| matches!(cli.command, Command::Run { .. }));
    let play_log = if is_run { Some(unsafe { play_log::start() }) } else { None };
    agility::choose();
    // The compiled replacement shaders this exe carries, written out where no
    // `shader-replace` folder is beside it (SAFETY: still no other thread).
    let bundled = if asks_help { None } else { unsafe { bundled_shaders::ensure() } };
    darner_core::logging::init();
    match &play_log {
        Some(Ok(log)) => println!("log            {}", log.display()),
        Some(Err(why)) => println!("log            no play log: {why}"),
        None => {}
    }
    if let Some(line) = bundled {
        println!("shaders        {line}");
    }
    for line in &folder_lines {
        println!("folders        {line}");
    }
    darner_tracy::thread_name("darner-main");
    darner_tracy::wait_for_profiler();
    let cli = Cli::parse_from(args);
    #[cfg(darner_profile_train)]
    if is_run {
        std::thread::Builder::new().name("darner-profile".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(180));
            match training_snapshot() {
                Ok(()) => println!("Darner training profile saved"),
                Err(e) => eprintln!("Darner profile error {e}"),
            }
        })?;
    }
    darner_core::i18n::initialize(cli.lang.as_deref());
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            // `DARNER_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = view_limit_from_env(std::env::var("DARNER_VIEW_LIMIT").ok().as_deref()) {
                darner_hle::translate_as_host(n);
            }
            translate::run(paths, validate, pipelines, list, jobs.map(std::num::NonZeroUsize::get))
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            // The log's first lines: which darner this is and what it runs on.
            header::print(&run_options(unimplemented, strict, execute, console, stream_budget, card_budget, title_args.len()));
            // Save the real executable path, then apply the mod alias before
            // querying the driver. Loading `nvapi64.dll` can pull in a
            // `winmm.dll` proxy beside darner.exe as its own dependency.
            // A proxy or mod reads the process' name once, in its
            // `DllMain`, so `DARNER_HOST_NAME` (see `host_name::apply`) has to
            // be in place by then, or a patch gated on that name stays off.
            #[cfg(windows)]
            let own = nvprofile::own_path();
            let host = execute.then(host_name::apply);
            #[cfg(windows)]
            let read = nvprofile::startup_heap(own);
            #[cfg(not(windows))]
            let read: Option<(Option<u32>, bool)> = None;
            darner_hle::settings::shader_heap_is(read.map(|(mb, _)| mb));
            // NVIDIA's shader heap at the driver's 512 MiB: offered once, raised as administrator.
            if execute {
                heap_offer::at_start(read.map(|(mb, _)| mb));
            }
            // NVIDIA's and AMD's files this start would use and lacks, offered once (Darner's
            // start), before the menu's choices prepare anything from their folders.
            if execute {
                sdk_offer::at_start(&exe);
            }
            // The start options chosen in the settings menu, where the
            // environment and the command line leave them.
            let (stream_budget, card_budget) = run::menu_choices(&exe, stream_budget, card_budget);
            // A newer release out? Asked in the background (the menu's switches are set now).
            if execute {
                update_check::start();
            }
            // Darner's preloader, before the title (the menu's settings are in the environment
            // now, and the preload's process inherits them).
            if execute {
                preload::start::before_run(&exe);
            }
            if let Some(host) = host {
                advisor::check(read.and_then(|(mb, same_profile)| same_profile.then_some(mb)));
                mods::load_all(host);
            }
            run::run(
                &exe,
                unimplemented,
                strict,
                execute,
                console,
                stream_budget,
                card_budget,
                &title_args,
                bare && play_log.is_some(),
            )
        }
        Command::Config => show_config(),
        Command::ZipLogs => ziplogs::run(),
        Command::Profiles { data } => profile_pick::preview(&data),
        Command::Preload { exe, jobs, used, all, record, these, dir } => match these {
            Some(these) => preload::child_process(&preload::child_dir(dir)?, &these),
            None => preload::run(exe.as_deref(), jobs.map(std::num::NonZeroUsize::get), used, all, record),
        },
        Command::ClearShaders { exe } => preload::start::clear_shaders(exe.as_deref()),
        Command::GetDlss => sdk_offer::get_dlss(),
        Command::GetFsr => sdk_offer::get_fsr(),
        #[cfg(windows)]
        Command::NvProfile { mb, remove, exes } => {
            if remove {
                nvprofile::remove()
            } else if let Some(mb) = mb {
                let names = nvprofile::exe_names(Some(&nvprofile::own_name()), &exes);
                nvprofile::install(mb, &names)
            } else {
                nvprofile::status(&exes)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{describe_game_dir, parse_budget_mb, Cli};
    use clap::Parser;

    #[test]
    fn budget_parser_accepts_positive_values_without_shift_overflow() {
        assert_eq!(parse_budget_mb("1").unwrap(), 1);
        assert_eq!(parse_budget_mb("1048576").unwrap(), 1_048_576);
        assert!(parse_budget_mb("0").is_err());
        assert!(parse_budget_mb("1048577").is_err());
        assert!(parse_budget_mb("18446744073709551615").is_err());
    }

    #[test]
    fn run_budgets_reject_zero_and_values_above_one_tib() {
        for option in ["--stream-budget", "--card-budget"] {
            for value in ["0", "1048577"] {
                let parsed = Cli::try_parse_from(["darner", "run", "game.exe", option, value]);
                assert!(parsed.is_err(), "{option} {value} should be rejected");
            }
        }
        assert!(Cli::try_parse_from([
            "darner",
            "run",
            "game.exe",
            "--stream-budget",
            "1048576",
            "--card-budget",
            "1"
        ])
        .is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn nv_profile_remove_rejects_install_and_executable_arguments() {
        for args in [["--mb", "1024"], ["--exe", "other.exe"]] {
            let parsed = Cli::try_parse_from(["darner", "nv-profile", "--remove", args[0], args[1]]);
            assert_eq!(
                parsed.err().unwrap().kind(),
                clap::error::ErrorKind::ArgumentConflict
            );
        }
        assert!(Cli::try_parse_from(["darner", "nv-profile", "--remove"]).is_ok());
        assert!(
            Cli::try_parse_from(["darner", "nv-profile", "--mb", "1024", "--exe", "other.exe"])
                .is_ok()
        );
    }

    #[test]
    fn config_distinguishes_a_game_file_from_its_directory() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        assert_eq!(describe_game_dir(Some(dir)), dir.display().to_string());
        assert!(describe_game_dir(Some(&dir.join("Cargo.toml"))).contains("expected a directory"));
    }
}

/// `darner run`'s options in words, for the log's `launch` line: the ones
/// given, without the title's path or its arguments' text.
fn run_options(
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Option<Console>,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: usize,
) -> String {
    let mut options = Vec::new();
    match console {
        Some(Console::SeriesX) => options.push("--console series-x".to_owned()),
        Some(Console::SeriesS) => options.push("--console series-s".to_owned()),
        None => options.push("no --console (the settings menu's choice, else Series X)".to_owned()),
    }
    if execute {
        options.push("--execute".to_owned());
    }
    if strict {
        options.push("--strict".to_owned());
    }
    if matches!(unimplemented, Unimplemented::Zero) {
        options.push("--unimplemented zero".to_owned());
    }
    if let Some(mb) = stream_budget {
        options.push(format!("--stream-budget {mb}"));
    }
    if let Some(mb) = card_budget {
        options.push(format!("--card-budget {mb}"));
    }
    if title_args > 0 {
        options.push(format!("{title_args} arguments for the title"));
    }
    options.join(" ")
}

#[cfg(test)]
#[test]
fn run_options_are_said_without_the_titles_path() {
    assert_eq!(
        run_options(Unimplemented::Trap, false, true, Some(Console::SeriesS), None, Some(6144), 0),
        "--console series-s --execute --card-budget 6144"
    );
    assert_eq!(
        run_options(Unimplemented::Zero, true, false, None, Some(2500), None, 2),
        "no --console (the settings menu's choice, else Series X) --strict --unimplemented zero --stream-budget 2500 2 arguments for the title"
    );
}

fn describe_game_dir(path: Option<&std::path::Path>) -> String {
    match path {
        Some(p) if p.is_dir() => p.display().to_string(),
        Some(p) if p.is_file() => format!("{}  (expected a directory, got a file)", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    }
}

fn show_config() -> Result<()> {
    let cfg = darner_core::Config::load()?;
    let game = describe_game_dir(cfg.game_dir.as_deref());
    let tag = darner_core::i18n::language();
    let lang_name = darner_core::i18n::language_name(tag).unwrap_or(tag);
    println!("language    : {tag} ({lang_name})");
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = darner_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn preload_takes_a_scope_and_hides_its_child_arguments() {
    assert!(Cli::try_parse_from(["darner", "preload"]).is_ok());
    let os = |a: &[&str]| a.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
    assert!(starts_bare(&os(&["darner"])), "a double click");
    assert!(starts_bare(&os(&["darner", "--preload"])), "an old Steam shortcut");
    assert!(!starts_bare(&os(&["darner", "preload"])), "the command");
    assert!(!starts_bare(&os(&["darner", "--preload", "x"])));
    assert!(Cli::try_parse_from(["darner", "preload", "game.exe", "--all", "--jobs", "4"]).is_ok());
    assert!(Cli::try_parse_from(["darner", "preload", "--used", "--all"]).is_err());
    assert!(Cli::try_parse_from(["darner", "preload", "--jobs", "0"]).is_err());
    assert!(Cli::try_parse_from(["darner", "preload", "--dir", "d", "--these", "1,2"]).is_ok());
    // A child needs both, and is no whole preload.
    assert!(Cli::try_parse_from(["darner", "preload", "--these", "1,2"]).is_err());
    assert!(Cli::try_parse_from(["darner", "preload", "--dir", "d"]).is_err());
    assert!(Cli::try_parse_from(["darner", "preload", "game.exe", "--dir", "d", "--these", "1"]).is_err());
    assert!(Cli::try_parse_from(["darner", "clear-shaders"]).is_ok());
    assert!(Cli::try_parse_from(["darner", "clear-shaders", "game.exe"]).is_ok());
}

#[cfg(test)]
#[test]
fn translate_requires_a_positive_worker_count() {
    let zero = Cli::try_parse_from(["darner", "translate", "--jobs", "0"]);
    assert_eq!(zero.err().unwrap().kind(), clap::error::ErrorKind::ValueValidation);
    assert!(Cli::try_parse_from(["darner", "translate", "--jobs", "1"]).is_ok());
    assert!(Cli::try_parse_from(["darner", "translate"]).is_ok());
}

/// Paths given on the command line, or the game directory (`DARNER_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    use anyhow::Context;

    let paths = if paths.is_empty() {
        vec![darner_core::Config::load()?.game_dir.context("no paths given and DARNER_GAME_DIR is not set")?]
    } else {
        paths
    };
    for root in &paths {
        std::fs::metadata(root).with_context(|| format!("opening scan root {}", root.display()))?;
    }
    Ok(paths)
}

#[cfg(test)]
#[test]
fn scans_report_a_missing_root_even_when_another_exists() {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let missing = file.join("missing");
    assert!(default_paths(vec![file.clone()]).is_ok());
    let err = default_paths(vec![file, missing.clone()]).unwrap_err();
    assert!(err.to_string().contains(&*missing.to_string_lossy()));
}

/// Parses the diagnostic null-slot override. Trim shell-added whitespace, as other DARNER switches do.
fn view_limit_from_env(value: Option<&str>) -> Option<u32> {
    value.and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod view_limit_tests {
    use super::view_limit_from_env;

    #[test]
    fn view_limit_accepts_shell_whitespace() {
        assert_eq!(view_limit_from_env(Some(" 1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("1024 ")), Some(1024));
        assert_eq!(view_limit_from_env(Some("\t1024\n")), Some(1024));
    }

    #[test]
    fn view_limit_ignores_missing_or_invalid_values() {
        for value in [None, Some(""), Some("   "), Some("abc"), Some("4294967296")] {
            assert_eq!(view_limit_from_env(value), None, "{value:?}");
        }
    }
}
