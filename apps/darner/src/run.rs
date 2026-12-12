use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Option<Console>,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: &[String],
    close_start_console: bool,
) -> Result<()> {
    use std::sync::Arc;
    use darner_hle::{HleResolver, HostPolicy};
    use darner_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    // A title that relaunched itself: the old process must be gone first.
    darner_hle::modules::lifecycle::wait_for_previous();
    let cfg = darner_core::Config::load()?;
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let prepared = darner_loader::prepare(&original)?;
    let original_hash = prepared.original_hash.clone();
    let hash = prepared.original_hash.to_hex();
    let build = darner_game::identify(&hash);
    match build {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    let title_dir = title_dir_of(exe);
    let title = title_of(exe);
    let settings = title_settings(&cfg, &title);
    let keep = darner_hle::settings::layer_value(&settings, "keep_graphics_pipelines");
    let keep_env = std::env::var_os("DARNER_KEEP_GRAPHICS_PIPELINES");
    // (Darner's F1 > Memory > Free idle pipelines is this release: its
    // `DARNER_PIPELINE_RELEASE=0` keeps them, `pipelines_released`.)
    let release = std::env::var("DARNER_PIPELINE_RELEASE").ok();
    darner_hle::modules::d3d12x::configure_graphics_pipeline_residency(
        keep_graphics_pipelines(keep_env.as_deref(), keep.as_deref()) || !pipelines_released(release.as_deref()),
    );
    let images = cfg.cache_subdir("images")?;
    darner_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?, pipelines_dir(&cfg, &settings)?);
    // Our replacement shaders, before the title starts.
    darner_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    // DirectStorage's decoded results, beside the translations.
    darner_hle::modules::dstorage::use_cache(cfg.cache_subdir("dstorage")?);
    // Keep an owner in this scope until the watchdog guard has joined its worker.
    let image = Arc::new(darner_loader::load(&prepared, &images)?);
    // The title's watchdog is fed while a draw or dispatch waits for its
    // pipeline (`darner_gpu::pipeline`, "wait for every pipeline").
    if let Some(heartbeat) = darner_loader::watchdog_heartbeat(image.base(), &original_hash) {
        darner_hle::modules::d3d12x::feed_watchdog_at(heartbeat);
    }

    // The program is mapped from the copy `load` wrote: the file's bytes
    // and their patched copy are not read again, and were held for the
    // whole run (two blocks of 114.7 MB each for the title, in
    // physical memory: one run's memory map).
    drop(prepared);
    darner_hle::runtime::set_main_image(image.base());
    darner_hle::runtime::set_image_path(image.base(), exe);
    darner_hle::modules::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    // With more than one player profile, who plays is asked here, before the title's storage
    // and saves are read (`darner_hle::profiles`): a profile other than the first has its own.
    let (storage, shared) = crate::profile_pick::storage_for(storage)?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    darner_hle::modules::files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    darner_hle::modules::files::mount_at('T', &temp);
    // F1's IMPORT SAVE staged a save: put in place before the title reads its storage
    // (`darner_hle::save_share`); EXPORT and IMPORT use the data and `Saves` folders.
    if let Some(data) = storage.parent()
        && let Some(line) = darner_hle::save_share::start(data, title_dir)
    {
        println!("saves          {line}");
    }
    darner_hle::runtime::set_title(darner_hle::runtime::Title { storage, shared, ..title });
    // The first start offers auto-detect's picks for this PC, once (F1 > Tools > AUTO-DETECT
    // runs it again), before the console and the settings are read.
    if console.is_none() {
        darner_hle::settings::first_start_auto_detect(&darner_hle::runtime::title().settings_file());
    }
    // The command line's console, else the one chosen in the settings menu
    // (kept beside the settings file), else Darner's choice by the card: a
    // Series S on a card of 8 GB or less, else a Series X
    // (`darner_gpu::smallcard`).
    let chosen = darner_hle::settings::chosen_console(&darner_hle::runtime::title().settings_file());
    darner_hle::settings::console_from_command_line(console.is_some());
    let console = console.unwrap_or_else(|| match chosen {
        Some(true) => Console::SeriesS,
        Some(false) => Console::SeriesX,
        None => console_by_card(),
    });
    darner_hle::console::set(match console {
        Console::SeriesX => darner_hle::console::Console::SeriesX,
        Console::SeriesS => darner_hle::console::Console::SeriesS,
    });
    println!("console        {}", darner_hle::console::current().name());
    // No output size chosen: the monitor's, where it is smaller than the title's 3840x2160.
    darner_hle::settings::fit_resolution_to_monitor(
        &darner_hle::runtime::title().settings_file(),
        matches!(console, Console::SeriesS),
        monitor_size(),
    );
    darner_hle::cardmem::ask(card_budget.map(|mb| mb << 20));
    let dlls = darner_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        darner_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    // The title's Bink exports go through the movie skipper when
    // DARNER_SKIP_BINK / DARNER_SKIP_INTRO ask for it (bound as before otherwise).
    let with_dlls = darner_hle::modules::bink::SkipMovies { inner: &with_dlls };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }

    // Native PlayStation button prompts (Cross / Circle / Square / Triangle / L1-R2 / Touchpad)
    // and PC Keyboard key-cap prompts:
    //   DARNER_PROMPTS=auto (default), chosen once at start:
    //     DARNER_CONTROLS=mnk                      -> keyboard key caps
    //     a DualSense/DS4 pad is connected       -> PlayStation prompts
    //     DARNER_CONTROLS=pad, or an XInput pad    -> stock Xbox prompts
    //     no controller at all                   -> keyboard key caps
    //   DARNER_PROMPTS=playstation|ps|dualsense: force PlayStation prompts
    //   DARNER_PROMPTS=keys|keycaps|keyboard|kb: force PC keyboard key-cap prompts
    //   DARNER_PROMPTS=xbox: keep stock Xbox prompts
    {
        let style = match prompts_asked(std::env::var_os("DARNER_PROMPTS").as_deref()) {
            PromptsAsked::Auto => auto_prompt_style(),
            PromptsAsked::Xbox => None,
            PromptsAsked::Forced(style) => Some(style),
        };
        if let Some(style) = style {
            let label = match style {
                darner_game::prompts::Style::PlayStation => "PlayStation symbols",
                darner_game::prompts::Style::KeyCaps => "Keyboard key caps",
            };
            
            if style == darner_game::prompts::Style::KeyCaps
                && darner_hle::modules::gameinput::mouse::mnk_enabled()
            {
                darner_game::prompts::use_bound_keys(
                    darner_hle::modules::gameinput::mouse::bound_keys(),
                );
            }
            
            if let Some(b) = build {
                match unsafe { darner_game::prompts::hook::install(&image, b.key_prompts, style) } {
                    Ok(()) => println!("prompts        {label}: hook placed"),
                    Err(refused) => println!("prompts        {label}: {refused}"),
                }
            }
        }
        darner_hle::modules::gameinput::install_dualsense_triggers();
    }
    // Reserve a virtual-only cushion below 4 GiB before the host D3D12 device
    // (e.g. AMD `amdxc64.dll`) is created, so the title's 32-bit descriptor
    // heap reservation always fits.
    darner_hle::modules::xmem::reserve_low4g_cushion();
    // Release DualSense adaptive triggers and stop pad rumble if `run` returns
    // normally or unwinds after startup.
    struct PadReleaseGuard;
    impl Drop for PadReleaseGuard {
        fn drop(&mut self) {
            darner_hle::modules::gameinput::shutdown();
        }
    }
    let _pad_release = PadReleaseGuard;
    // Which processors title threads run on, before anything starts one.
    darner_hle::modules::placement::start();
    // The settings file before the hooks that read it.
    darner_hle::settings::load(darner_hle::runtime::title().settings_file());
    if let Some(res) = darner_hle::settings::requested_resolution() {
        let series_s = matches!(console, Console::SeriesS);
        // F1 > Picture > Aspect ratio on the Series X 2560x1440 picture (`crate::picture`).
        let res = crate::picture::with_aspect(res, series_s);
        if crate::picture::native_profile(res) {
            let legacy = if darner_hle::modules::d3d12x::virtual_hud() {
                anyhow::ensure!(!series_s, "experimental virtual HUD requires Series X");
                let size = darner_hle::modules::d3d12x::selected_virtual_size(res)
                    .context("HUD dimensions exceed supported texture limits")?;
                crate::hud_virtual::install(image.base(), &hash, &original, res)?;
                size
            } else {
                (3840, 2160)
            };
            // SAFETY: the mapped image is live and no title thread has started.
            unsafe { crate::hooks::ultrawide_output(&hash, image.base(), series_s, res, legacy)? };
            let _ = darner_core::NATIVE_OUTPUT.set(res);
            println!("resolution     native SDR display mode {}x{}", res.0, res.1);
        } else {
            crate::hooks::ui_pool_for_resolution(&hash, image.base(), series_s, res);
        }
    } else if matches!(console, Console::SeriesS) {
        darner_hle::modules::d3d12x::set_default_present_cap(1920, 1080);
    }
    drop(original);
    darner_loader::report_crashes();
    darner_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    darner_hle::modules::kernel::report_host_aborts();
    darner_hle::runtime::use_console_timers();
    // Every thread's stack when the title stops for good (the stall observer).
    darner_hle::modules::d3d12x::stacks_at_stall(darner_loader::dump_stacks);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    // Before any hook: it aims the title's instructions at moved arrays, and a detour's copy of some would not follow.
    crate::subrender::recording_threads(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::hooks::fence_wait(&hash, image.base());
    crate::hooks::audio_mix_unlock(&hash, image.base());
    crate::hooks::spatial_audio_init(&hash, image.base());
    crate::hooks::capacities(&hash, image.base());
    crate::hooks::range_allocator(&hash, image.base());
    crate::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    dlss(&hash, &image)?;
    // The scene at the 2560x1440 output's full size with the title's own upscaler (`native_1440p`).
    crate::native_1440p::install(&hash, image.base(), matches!(console, Console::SeriesX));
    if darner_hle::modules::d3d12x::virtual_hud()
        && let Some(mode) = darner_game::hooks::hooks(&hash).and_then(|hooks| hooks.upscaler_mode)
        && let Some(&output) = darner_core::NATIVE_OUTPUT.get()
        && crate::hooks::frame_reset_for_hud(image.base(), &mode)
    {
        crate::hud_virtual::configure_live(image.base(), image.base() + mode.reset_request, output);
    }
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    crate::hooks::settings(&hash, image.base());
    crate::hooks::lod_scale(&hash, image.base());
    crate::hooks::first_person(&hash, image.base());
    crate::hooks::population(&hash, image.base());
    crate::hooks::rain_height_range(&hash, image.base());
    // `DARNER_RECORD_GUARD=0` (on by default; F1 > Advanced): the title's record
    // sets kept from passing their 16-bit capacity (`record_guard`).
    crate::record_guard::install(&hash, image.base());
    // F1 > Screen effects: aim and speed vignette, lens flare, weather (`crate::picture`).
    // SAFETY: the mapped title image; no title thread runs yet.
    #[cfg(windows)]
    unsafe {
        crate::picture::title_patches(image.base(), image.info().size_of_image as usize)
    };
    // The mouse on the world map (build 1.0.2.1 only), before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { darner_hle::mapmouse::install(image.base()) };
    crate::copyback::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    #[cfg(feature = "diagnostics")]
    crate::hooks::mip_counts(&hash, image.base());
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::heap_events::heap_events(&hash, image.base());
    // Direct 1:1 mouse camera (`DARNER_MOUSE_CAMERA=direct`), before the title runs.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { darner_hle::mousehook::install(image.base()) };
    // Keyboard driving and the vehicle camera auto-center switch (both opt-in).
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { darner_hle::vehicle::install(&hash, image.base()) };
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    darner_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // Start only after setup succeeds, immediately before title code can run.
    // The guard joins its worker before the mapped image is released.
    let _title_watchdog = quiet_title_watchdog(image.base(), &original_hash);
    // The screen stays on while the title runs (`DARNER_KEEP_AWAKE=0`: the power
    // plan's own timeout): the pad's input reaches the title through GameInput's
    // synthetic pad, which the system's activity timer never counts.
    let _awake = if darner_hle::awake::asked() {
        let held = darner_hle::awake::hold();
        println!(
            "display        {}",
            if held.is_some() { "the screen stays on while the title runs" } else { "the screen could not be held on: the power plan's timeouts apply" }
        );
        held
    } else {
        println!("display        the power plan's own screen timeout (DARNER_KEEP_AWAKE=0)");
        None
    };
    // SAFETY: imports are bound; from here on we run title code.
    let main =
        unsafe { image.clone().spawn_main(dlls, darner_hle::modules::placement::title_thread)? };
    // Setup succeeded and no startup prompt is pending. The play log's pipes
    // are already installed, so a private launcher console can now go away.
    crate::bare_start::close_own_console_after_start(close_start_console);
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    drop(_title_watchdog);
    println!("title exited with {code}");
    Ok(())
}

/// The title beside `exe`, from its manifest (a missing one leaves id 0 and no
/// storage quota).
fn title_of(exe: &Path) -> darner_hle::runtime::Title {
    let title_dir = title_dir_of(exe);
    let manifest = std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    darner_hle::runtime::Title::from_manifest(&manifest)
}

/// The title's settings file (`settings.ini` in its data folder).
fn title_settings(cfg: &darner_core::Config, title: &darner_hle::runtime::Title) -> std::path::PathBuf {
    cfg.data_dir.join(format!("{:08X}", title.id)).join("settings.ini")
}

/// The folder a run of the title at `exe` keeps its pipelines in
/// ([`pipelines_dir`]), for the preloader (`crate::preload`); without `exe`,
/// `DARNER_PIPELINE_CACHE_DIR`, else the cache's `pipelines`.
pub(crate) fn pipelines_for(exe: Option<&Path>) -> Result<std::path::PathBuf> {
    let cfg = darner_core::Config::load()?;
    let settings = exe.map_or_else(std::path::PathBuf::new, |exe| title_settings(&cfg, &title_of(exe)));
    pipelines_dir(&cfg, &settings)
}

/// The folder compiled pipelines are kept in: `DARNER_PIPELINE_CACHE_DIR`,
/// else `pipeline_cache_dir` of the title's settings file (read here, before
/// the title starts), else the cache's `pipelines`. A folder asked for that
/// is inside the source tree or cannot be made is said once, and the
/// cache's is used.
fn pipelines_dir(cfg: &darner_core::Config, settings: &Path) -> Result<std::path::PathBuf> {
    use darner_core::config::{PipelinesFrom, cache_dir_at, pipelines_override};
    let setting = darner_hle::settings::layer_value(settings, "pipeline_cache_dir");
    let env = std::env::var_os("DARNER_PIPELINE_CACHE_DIR");
    if let Some((dir, from)) = pipelines_override(env.as_deref(), setting.as_deref()) {
        let by = match from {
            PipelinesFrom::Env => "DARNER_PIPELINE_CACHE_DIR".to_owned(),
            PipelinesFrom::Settings => format!("pipeline_cache_dir in {}", settings.display()),
        };
        match cache_dir_at(&dir) {
            Ok(dir) => {
                let fixed = from == PipelinesFrom::Env && pipelines_override(None, setting.as_deref()).is_some();
                println!(
                    "pipelines      kept in {} (from {by}){}",
                    dir.display(),
                    if fixed { "; fixed by the environment: pipeline_cache_dir (DARNER_PIPELINE_CACHE_DIR)" } else { "" }
                );
                return Ok(dir);
            }
            Err(e) => tracing::warn!(
                "pipeline cache: {} (from {by}) cannot be used ({e:#}); the cache's pipelines folder is used",
                dir.display()
            ),
        }
    }
    cfg.cache_subdir("pipelines")
}

/// Whether warmed graphics pipelines stay resident: `DARNER_KEEP_GRAPHICS_PIPELINES`
/// when set, else `keep_graphics_pipelines` in settings.ini. The variable is read
/// trimmed, as `DARNER_PRELOAD` is: cmd's `set DARNER_KEEP_GRAPHICS_PIPELINES=1 && ...`
/// leaves `1 `, which was read as off with no word. Any value but `0` or `1` is
/// still off, and is now said.
fn keep_graphics_pipelines(env: Option<&std::ffi::OsStr>, setting: Option<&str>) -> bool {
    let Some(value) = env else {
        return setting == Some("on");
    };
    match value.to_str().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => {
            tracing::warn!(
                value = ?value,
                "DARNER_KEEP_GRAPHICS_PIPELINES: not 0 or 1, graphics pipelines are not kept resident"
            );
            false
        }
    }
}

/// Darner's `DARNER_PIPELINE_RELEASE` (F1 > Memory > Free idle pipelines): on
/// unless `0`. Off keeps every graphics pipeline made ahead, as
/// `DARNER_KEEP_GRAPHICS_PIPELINES=1` does: the same release, the base's.
fn pipelines_released(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

#[cfg(test)]
#[test]
fn darners_pipeline_release_is_on_unless_0() {
    assert!(pipelines_released(None));
    assert!(pipelines_released(Some("1")));
    assert!(pipelines_released(Some("")));
    assert!(!pipelines_released(Some("0")));
    assert!(!pipelines_released(Some(" 0 ")));
}

#[cfg(test)]
mod pipeline_residency_tests {
    use super::keep_graphics_pipelines;
    use std::ffi::OsStr;

    #[test]
    fn residency_is_opt_in_and_environment_overrides_the_settings_file() {
        assert!(!keep_graphics_pipelines(None, None));
        assert!(!keep_graphics_pipelines(None, Some("default")));
        assert!(!keep_graphics_pipelines(None, Some("off")));
        assert!(keep_graphics_pipelines(None, Some("on")));
        assert!(keep_graphics_pipelines(Some(OsStr::new("1")), Some("off")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("0")), Some("on")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("invalid")), Some("on")));
    }

    #[test]
    fn the_environment_value_is_read_trimmed() {
        // cmd's `set NAME=1 && darner ...` keeps the space before `&&`.
        assert!(keep_graphics_pipelines(Some(OsStr::new("1 ")), None));
        assert!(keep_graphics_pipelines(Some(OsStr::new(" 1\t")), Some("off")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("0 ")), Some("on")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("")), Some("on")));
        assert!(!keep_graphics_pipelines(Some(OsStr::new("11")), None));
    }
}

/// The title's calls into the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`) go to `darner_gpu::bvh`, which answers the prebuild with the host's
/// sizes and the build, rehydrate and copy calls with host structures alone (the prebuild with
/// the DLL's own when the host has no ray tracing), and the title's structure memory is the
/// layer's buffers (`crate::hooks::bvh_memory`). Only if all four imports are there and both
/// memory functions are detoured; else no import is touched (a detour placed runs the function
/// as it was), and nothing builds the title's structures.
fn bvh_builder(image: &darner_loader::LoadedImage, hash: &str) -> Result<()> {
    use darner_hle::bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    // All four first: one missing, or bound to nothing (the prebuild's is called without host
    // ray tracing), leaves every slot as it was.
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

/// Unless `DARNER_UPSCALER=off` (or `0`): the title's FidelityFX upscaler is answered
/// by DLSS, FSR or DittoSR (`darner_gpu::dlss`, `darner_gpu::fsr`): the four
/// FidelityFX imports go to the layer and the title's upscaler pick is
/// detoured to the FidelityFX path. Everything is checked first (the build's
/// hooks, the imports, NGX, AMD's runtime and DittoSR's on the host device);
/// each one missing is said, and with none the title is left as it is.
fn dlss(hash: &str, image: &darner_loader::LoadedImage) -> Result<()> {
    use darner_hle::dlss;
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let mode = darner_game::hooks::hooks(hash).and_then(|h| h.upscaler_mode);
    if !dlss::wanted() {
        if let Some(mode) = mode {
            crate::hooks::upscaler_mode_pick_only(image.base(), &mode);
        }
        return Ok(());
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
        if let Some(mode) = mode {
            crate::hooks::upscaler_mode_pick_only(image.base(), &mode);
        }
    };
    let Some(mode) = mode else {
        println!("dlss           not used: no hooks for this build (the upscaler's pick)");
        dlss::not_used("no hooks for this build (the upscaler's pick)");
        return Ok(());
    };
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(());
    }
    // Each upscaler readied by itself: one missing leaves the other.
    let mut ready = false;
    let (amd, ditto) = (darner_hle::ffx::Library::Amd, darner_hle::ffx::Library::Ditto);
    for (upscaler, name, prepared) in [
        (dlss::DLSS, "DLSS", dlss::prepare()),
        (dlss::FSR, "FSR", darner_hle::fsr::prepare(amd)),
        (dlss::DITTO, "DittoSR", darner_hle::fsr::prepare(ditto)),
    ] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        not_used("neither DLSS, FSR nor DittoSR is there");
        // #4191: frame generation goes by the layer's upscaler, and the menu
        // still takes it; said here, with what an UPDATE package alone lacks.
        println!("dlss           no frame generation in this run either: it goes by the layer's upscaler");
        if let Some(hint) = std::env::current_exe().ok().as_deref().and_then(Path::parent).and_then(runtimes_hint) {
            println!("dlss           {hint}");
        }
        return Ok(());
    }
    // The imports first: only the FidelityFX path calls them, and it is not
    // taken until the pick is detoured. The console's FidelityFX code is
    // never called.
    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (DARNER_UPSCALER)");
    }
    if crate::hooks::upscaler_mode(image.base(), &mode) {
        // Frame generation goes by the upscaler dispatch's inputs.
        crate::hooks::camera_source(hash, image.base());
        // Each generator's answer: NGX's where DLSS's prepare made it
        // ready, AMD's where its runtime loads (`darner_hle::ffx::prepare`).
        for line in darner_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
        apply_rr_patches(hash, image.base());
    }
    Ok(())
}

/// Applies the title patches for DLSS Ray Reconstruction (`DARNER_RR=1`) when
/// NGX confirmed Ray Reconstruction support at startup.
fn apply_rr_patches(hash: &str, base: usize) {
    use darner_hle::dlss;
    if !dlss::rr_ready() {
        return;
    }
    let Some(sites) = darner_game::identify(hash)
        .map(|b| b.rr_patches)
        .filter(|sites| !sites.is_empty())
    else {
        println!("title patch    DARNER_RR=1: Ray Reconstruction patches are not known for this build");
        return;
    };
    let quality = darner_hle::settings::rr_reflection_quality();
    dlss::set_reflection_quality(quality);
    let mut applied = 0usize;
    for p in sites {
        // SAFETY: the build hash matches `KNOWN_BUILDS`, `darner_loader::patch` verifies
        // the exact stock bytes before writing, and no title thread has started yet.
        match unsafe { darner_loader::patch(base + p.rva, p.expect, p.write) } {
            Ok(()) => applied += 1,
            Err(e) => {
                tracing::warn!("title patch    DARNER_RR=1, {} at title+{:#x} not applied: {e}", p.name, p.rva);
            }
        }
    }
    if applied == sites.len() {
        dlss::set_reflection_routes(true, true);
        let tier = match quality {
            0 => "low (full-grid, 0.25 spp)",
            1 => "medium (full-grid, 0.50 spp)",
            2 => "high (full-grid, 0.75 spp)",
            _ => "ultra (full-grid, 1.00 spp)",
        };
        println!("title patch    DARNER_RR=1: {applied} Ray Reconstruction patches applied; reflection_quality={tier}");
    } else {
        println!("title patch    DARNER_RR=1: only {applied}/{} Ray Reconstruction patches applied; reflection routes kept stock", sites.len());
    }
}

/// What to say where neither the `fsr` nor the `dlss` folder is in
/// `exe_dir` (darner.exe's): an UPDATE package extracted into a new folder
/// has neither, and then no upscaler or frame generation of the layer's.
fn runtimes_hint(exe_dir: &Path) -> Option<&'static str> {
    (!exe_dir.join("fsr").is_dir() && !exe_dir.join("dlss").is_dir()).then_some(
        "neither an fsr nor a dlss folder is beside darner.exe: the FULL package carries both, the UPDATE package neither (it goes over a FULL install); `darner get-dlss` and `darner get-fsr` fetch NVIDIA's and AMD's files from their own GitHub",
    )
}

#[cfg(test)]
mod runtimes_hint_tests {
    /// #4191: the UPDATE package alone has no `fsr` folder.
    #[test]
    fn the_hint_is_given_only_where_both_folders_are_missing() {
        let dir = std::env::temp_dir().join(format!("darner-runtimes-hint-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(super::runtimes_hint(&dir).is_some());
        std::fs::create_dir_all(dir.join("fsr")).unwrap();
        assert!(super::runtimes_hint(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The debugging aids (README): scheduled stack dumps.
#[cfg(feature = "diagnostics")]
fn diagnostics() {
    darner_loader::dump_stacks_on_schedule();
    darner_hle::modules::audio::timing_probe();
}

/// DLLs the host or our runtime provide are never taken from the title.
fn title_dll(host: &darner_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !darner_hle::registry().iter().any(|m| m.serves(dll))
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
struct LateDlls {
    host: darner_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: darner_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, darner_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, darner_loader::BindReport),
    ) -> Result<Option<usize>> {
        use darner_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = darner_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = darner_hle::HleResolver::new(self.host.clone());
                let old = darner_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = darner_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                // As at startup: Bink imports of DLLs loaded later too.
                let resolver = darner_hle::modules::bink::SkipMovies { inner: &resolver };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        // Released on every path out of `hold`, including a panicking `f`:
        // otherwise a panic inside a DLL load leaves the count at 1 and the
        // owner at a dead thread, and every later `hold` waits forever.
        struct Release<'a>(&'a LoaderLock);
        impl Drop for Release<'_> {
            fn drop(&mut self) {
                let mut owner = self.0.owner.lock().unwrap_or_else(|e| e.into_inner());
                owner.1 -= 1;
                if owner.1 == 0 {
                    owner.0 = None;
                    self.0.free.notify_one();
                }
            }
        }
        let _release = Release(self);
        f()
    }
}

#[cfg(test)]
mod loader_lock_tests {
    use super::LoaderLock;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    /// A panicking closure inside `hold` must not leak the lock: later
    /// `hold`s from other threads must still get in (pre-fix they hang,
    /// because the owner stays `Some(dead thread)` and the count at 1).
    #[test]
    fn hold_releases_the_lock_when_the_closure_panics() {
        let lock = Arc::new(LoaderLock::default());
        let panicked = {
            let lock = lock.clone();
            // Keep the panic message out of the test log.
            let hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(|_| {}));
            let result = std::thread::spawn(move || {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lock.hold(|| panic!("dll load failed"))))
            })
            .join()
            .expect("the worker thread itself must not panic");
            std::panic::set_hook(hook);
            result
        };
        assert!(panicked.is_err(), "the panic must propagate out of hold");

        let counter = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel();
        let worker = {
            let lock = lock.clone();
            let counter = counter.clone();
            std::thread::spawn(move || {
                lock.hold(|| {
                    counter.fetch_add(1, Ordering::SeqCst);
                });
                let _ = tx.send(());
            })
        };
        // Fail rather than hang if the lock leaked.
        assert!(
            rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "hold() deadlocked after a panicking load"
        );
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        let _ = worker.join();
    }
}

/// What `DARNER_PROMPTS` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptsAsked {
    /// `auto`, and unset, empty or unknown: chosen at start.
    Auto,
    /// `xbox`: the title's own prompts.
    Xbox,
    /// `playstation` (`ps`, `dualsense`) or `keys` (`keycaps`, `keyboard`, `kb`).
    Forced(darner_game::prompts::Style),
}

/// `DARNER_PROMPTS`, as [`darner_core::switch::word`] reads it.
fn prompts_asked(value: Option<&std::ffi::OsStr>) -> PromptsAsked {
    use darner_game::prompts::Style;
    let words = [
        "auto",
        "playstation",
        "ps",
        "dualsense",
        "keys",
        "keycaps",
        "keyboard",
        "kb",
        "xbox",
    ];
    match darner_core::switch::word_in("DARNER_PROMPTS", value, &words) {
        Some("xbox") => PromptsAsked::Xbox,
        Some("playstation" | "ps" | "dualsense") => PromptsAsked::Forced(Style::PlayStation),
        Some("keys" | "keycaps" | "keyboard" | "kb") => PromptsAsked::Forced(Style::KeyCaps),
        _ => PromptsAsked::Auto,
    }
}

/// The prompt style `DARNER_PROMPTS=auto` picks, once at start: key caps when
/// mouse & keyboard is asked for (`DARNER_CONTROLS=mnk`) or no controller is
/// connected, PlayStation symbols for a DualSense/DS4, else the stock Xbox
/// prompts (`None`).
fn auto_prompt_style() -> Option<darner_game::prompts::Style> {
    use darner_hle::modules::gameinput::{self, mouse::ControlsMode};
    let mode = gameinput::mouse::controls_mode();
    let style = pick_prompt_style(
        mode,
        gameinput::playstation_pad_present,
        gameinput::xinput_pad_present,
    );
    tracing::info!(
        controls = match mode {
            ControlsMode::Mnk => "mnk",
            ControlsMode::Pad => "pad",
            ControlsMode::Auto => "auto",
        },
        style = match style {
            Some(darner_game::prompts::Style::KeyCaps) => "key caps",
            Some(darner_game::prompts::Style::PlayStation) => "PlayStation",
            None => "Xbox",
        },
        "prompts: DARNER_PROMPTS=auto picked the button style"
    );
    style
}

/// [`auto_prompt_style`]'s choice; the pad checks are asked only when needed
/// (an empty XInput slot is slow to answer).
fn pick_prompt_style(
    mode: darner_hle::modules::gameinput::mouse::ControlsMode,
    playstation_pad: impl FnOnce() -> bool,
    xinput_pad: impl FnOnce() -> bool,
) -> Option<darner_game::prompts::Style> {
    use darner_game::prompts::Style;
    use darner_hle::modules::gameinput::mouse::ControlsMode;
    if mode == ControlsMode::Mnk {
        Some(Style::KeyCaps)
    } else if playstation_pad() {
        Some(Style::PlayStation)
    } else if mode == ControlsMode::Pad || xinput_pad() {
        None
    } else {
        Some(Style::KeyCaps)
    }
}

#[cfg(test)]
mod prompt_style_tests {
    use super::{PromptsAsked, pick_prompt_style, prompts_asked};
    use darner_game::prompts::Style;
    use darner_hle::modules::gameinput::mouse::ControlsMode;
    use std::ffi::OsStr;

    #[test]
    fn prompts_variable_maps_each_word_to_its_style() {
        let asked = |v: &str| prompts_asked(Some(OsStr::new(v)));
        assert_eq!(prompts_asked(None), PromptsAsked::Auto, "unset");
        assert_eq!(asked("auto"), PromptsAsked::Auto);
        assert_eq!(asked("xbox"), PromptsAsked::Xbox);
        for v in ["playstation", "ps", "dualsense", " PS "] {
            assert_eq!(asked(v), PromptsAsked::Forced(Style::PlayStation), "{v:?}");
        }
        for v in ["keys", "keycaps", "keyboard", "kb", "Keys\r"] {
            assert_eq!(asked(v), PromptsAsked::Forced(Style::KeyCaps), "{v:?}");
        }
    }

    #[test]
    fn prompts_variable_reads_empty_and_unknown_as_auto() {
        for v in ["", "key", "playstation5", "1"] {
            let asked = prompts_asked(Some(OsStr::new(v)));
            assert_eq!(asked, PromptsAsked::Auto, "{v:?}");
        }
    }

    #[test]
    fn mouse_and_keyboard_asked_for_shows_key_caps_even_with_pads() {
        assert_eq!(pick_prompt_style(ControlsMode::Mnk, || true, || true), Some(Style::KeyCaps));
    }

    #[test]
    fn playstation_pad_shows_playstation_symbols() {
        assert_eq!(pick_prompt_style(ControlsMode::Auto, || true, || false), Some(Style::PlayStation));
        assert_eq!(pick_prompt_style(ControlsMode::Pad, || true, || false), Some(Style::PlayStation));
    }

    #[test]
    fn xbox_pad_or_pad_mode_keeps_xbox_prompts() {
        assert_eq!(pick_prompt_style(ControlsMode::Auto, || false, || true), None);
        assert_eq!(pick_prompt_style(ControlsMode::Pad, || false, || false), None);
    }

    #[test]
    fn no_controller_shows_key_caps() {
        assert_eq!(pick_prompt_style(ControlsMode::Auto, || false, || false), Some(Style::KeyCaps));
    }

    #[test]
    fn mnk_never_asks_about_pads() {
        let style = pick_prompt_style(
            ControlsMode::Mnk,
            || panic!("PlayStation check asked"),
            || panic!("XInput check asked"),
        );
        assert_eq!(style, Some(Style::KeyCaps));
    }
}

/// Whether F1's ReBAR row, saved as `saved` (none: never chosen), keeps
/// ReBAR off: anything but `1`, as Darner ships it.
fn rebar_off(saved: Option<&str>) -> bool {
    saved.map(str::trim) != Some("1")
}

#[cfg(test)]
#[test]
fn rebar_is_off_until_the_player_turns_it_on() {
    assert!(rebar_off(None));
    assert!(rebar_off(Some("0")));
    assert!(!rebar_off(Some("1")));
    assert!(!rebar_off(Some(" 1 ")));
}

/// The start options chosen in the settings menu (its own file beside the
/// title's settings file, `darner_hle::settings`): each variable the
/// environment does not set is set from it, each budget the command line
/// does not give is taken from it. Run before the advisor, mods and title.
/// F1 > Controls' rows from Darner (`darner_hle::settings`' start options),
/// each to its variable for this start unless the environment set it: MOUSE
/// CAPTURE, DIRECT MOUSE AIM, MAP KEY SPEED, ENGLISH KEYBOARD, OTHER
/// CONTROLLERS and STADIA CONTROLLER. Then CONTROLS' DUALSENSE (NATIVE),
/// from the menu or the environment: pads only, the PlayStation pads read
/// beside XInput's and their prompts, unless those are set.
fn controls_choices(value: &dyn Fn(&str) -> Option<String>) {
    let set = |var: &'static str, to: &str, by_menu: bool| {
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::set_var(var, to) };
        if by_menu {
            darner_hle::settings::set_by_menu(var);
        }
        println!("settings       menu: {var}={to}");
    };
    for (_, var, to) in controls_menu_vars(value) {
        if std::env::var_os(var).is_none() {
            set(var, &to, true);
        }
    }
    if std::env::var("DARNER_CONTROLS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("dualsense")) {
        for (var, to) in [("DARNER_DUALSENSE", "1"), ("DARNER_PROMPTS", "playstation")] {
            if std::env::var_os(var).is_none() {
                set(var, to, false);
            }
        }
    }
}

/// [`controls_choices`]' variables from the menu's values (`value`): those
/// that differ from the default.
fn controls_menu_vars(value: &dyn Fn(&str) -> Option<String>) -> Vec<(&'static str, &'static str, String)> {
    let rows: [(&str, &'static str, fn(&str) -> Option<String>); 11] = [
        ("mouse_capture", "DARNER_MOUSE_CAPTURE", |v| (v == "0").then(|| "0".to_owned())),
        ("menu_mouse", "DARNER_MENU_MOUSE", |v| (v == "0").then(|| "0".to_owned())),
        ("bindings_only", "DARNER_BINDINGS_ONLY", |v| (v == "1").then(|| "1".to_owned())),
        ("wheel_hold", "DARNER_WHEEL_HOLD", |v| (v == "1").then(|| "1".to_owned())),
        ("wheel_sensitivity", "DARNER_WHEEL_SENS", |v| v.parse::<f32>().ok()
            .filter(|f| *f != 0.008 && (0.0005..=0.1).contains(f)).map(|_| v.to_owned())),
        ("map_drag_sensitivity", "DARNER_MAP_DRAG_SENS", |v| v.parse::<f32>().ok()
            .filter(|f| *f != 2.5 && (0.05..=50.0).contains(f)).map(|_| v.to_owned())),
        ("native_mouse", "DARNER_NATIVE_MOUSE", |v| (v == "0").then(|| "0".to_owned())),
        ("map_key_speed", "DARNER_KEY_STICK_MENU", |v| {
            darner_hle::settings::MAP_KEY_SPEEDS.iter().map(|(s, _)| *s).find(|s| !s.is_empty() && *s == v).map(str::to_owned)
        }),
        ("english_keyboard", "DARNER_IME_ENGLISH", |v| (v == "1").then(|| "1".to_owned())),
        ("generic_pads", "DARNER_GENERIC_PADS", |v| (v == "0").then(|| "0".to_owned())),
        ("hid_pads", "DARNER_HID_PADS", |v| (v == "0").then(|| "0".to_owned())),
    ];
    rows.iter().filter_map(|&(key, var, to)| Some((key, var, to(&value(key)?)?))).collect()
}

/// The title's settings file (`settings.ini` beside its storage folder in the data folder),
/// whose options the menu writes; `None` without a data folder.
pub(crate) fn settings_file(exe: &Path) -> Option<std::path::PathBuf> {
    let cfg = darner_core::Config::load().ok()?;
    let title_dir = title_dir_of(exe);
    let manifest = std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = darner_hle::runtime::Title::from_manifest(&manifest);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id)).ok()?;
    Some(storage.with_file_name("settings.ini"))
}

/// Apply the title settings used by the preload before selecting a device or
/// computing the translator fingerprint. The pipeline workers inherit them.
pub(crate) fn preload_menu_choices(settings: &Path) {
    let value = |key: &str| darner_hle::settings::menu_value(settings, key);
    darner_hle::settings::lighting_choices(settings);
    crate::picture::menu_choices(&value);
    let mut vars = darner_hle::settings::advanced_start_vars(&value);
    if let Some(count) = value("preload_workers").and_then(|kept| {
        darner_hle::settings::PRELOAD_WORKERS.iter().map(|(count, _)| *count).find(|count| !count.is_empty() && *count == kept)
    }) {
        vars.push(("DARNER_PRELOAD_JOBS", count));
    }
    for (var, to) in vars {
        if std::env::var_os(var).is_some() {
            continue;
        }
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::set_var(var, to) };
        darner_hle::settings::set_by_menu(var);
        println!("settings       menu: {var}={to}");
    }
}

pub fn menu_choices(exe: &Path, stream: Option<u64>, card: Option<u64>) -> (Option<u64>, Option<u64>) {
    let Some(settings) = settings_file(exe) else { return (stream, card) };
    let value = |key: &str| darner_hle::settings::menu_value(&settings, key);
    preload_menu_choices(&settings);
    let vars: [(&str, &'static str, fn(&str) -> Option<&'static str>); 24] = [
        ("controls", "DARNER_CONTROLS", |v| match v {
            "mnk" => Some("mnk"),
            "pad" => Some("pad"),
            "dualsense" => Some("dualsense"),
            _ => None,
        }),
        ("prompts", "DARNER_PROMPTS", |v| match v {
            "xbox" => Some("xbox"),
            "playstation" => Some("playstation"),
            "keys" => Some("keys"),
            _ => None,
        }),
        ("ds_triggers", "DARNER_DS_TRIGGERS", |v| match v {
            "0" => Some("0"),
            "1" => Some("1"),
            _ => None,
        }),
        ("ds_trigger_strength", "DARNER_DS_TRIGGER_STRENGTH", |v| match v {
            "medium" => Some("medium"),
            "weak" => Some("weak"),
            "off" => Some("off"),
            _ => None,
        }),
        ("ds_lightbar", "DARNER_DS_LIGHTBAR", |v| match v {
            "off" => Some("off"),
            "blue" => Some("blue"),
            "red" => Some("red"),
            "amber" => Some("amber"),
            "magenta" => Some("magenta"),
            "white" => Some("white"),
            _ => None,
        }),
        ("ds_haptics", "DARNER_DS_HAPTICS", |v| match v {
            "0" => Some("0"),
            "1" => Some("1"),
            _ => None,
        }),
        ("haptics_gain", "DARNER_HAPTICS_GAIN_DB", |v| match v {
            "0" => Some("0"),
            "4" => Some("4"),
            "6" => Some("6"),
            "8" => Some("8"),
            "10" => Some("10"),
            "12" => Some("12"),
            "14" => Some("14"),
            _ => None,
        }),
        ("mfg_unlocker", "DARNER_MFG_UNLOCKER", |v| (v == "1").then_some("1")),
        ("fg_backend", "DARNER_FG_BACKEND", |v| (v == "streamline").then_some("streamline")),
        ("perf_overlay", "DARNER_PERF_OVERLAY", |v| match v {
            "mini" => Some("mini"),
            "1" | "medium" => Some("medium"),
            _ => None,
        }),
        ("advisor", "DARNER_NO_ADVISOR", |v| (v == "0").then_some("1")),
        ("stretch", "DARNER_STRETCH", |v| (v == "1").then_some("1")),
        ("dlss_preset", "DARNER_DLSS_PRESET", |v| match v {
            "k" => Some("K"),
            "j" => Some("J"),
            "m" => Some("M"),
            "l" => Some("L"),
            _ => None,
        }),
        ("hdr", "DARNER_HDR", |v| (v == "1").then_some("1")),
        ("map_drag_invert", "DARNER_MAP_DRAG_INVERT", |v| (v == "1").then_some("1")),
        ("skip_intro", "DARNER_SKIP_BINK", |v| match v {
            "1" => Some("1"),
            "all" => Some("all"),
            _ => None,
        }),
        ("dark_title", "DARNER_DARK_TITLE", |v| match v {
            "1" => Some("1"),
            "0" => Some("0"),
            _ => None,
        }),
        ("dualsense", "DARNER_DUALSENSE", |v| match v {
            "1" => Some("1"),
            "0" => Some("0"),
            _ => None,
        }),
        ("display_mode", "DARNER_DISPLAY_MODE", |v| (v == "borderless").then_some("borderless")),
        ("panel_corner", "DARNER_PANEL_CORNER", |v| match v {
            "top-right" => Some("top-right"),
            "bottom-left" => Some("bottom-left"),
            "bottom-right" => Some("bottom-right"),
            _ => None,
        }),
        ("panel_opacity", "DARNER_PANEL_OPACITY", |v| match v {
            "0" => Some("0"),
            "25" => Some("25"),
            "75" => Some("75"),
            "100" => Some("100"),
            _ => None,
        }),
        ("panel_small_detail", "DARNER_PANEL_SMALL_DETAIL", |v| (v == "0").then_some("0")),
        ("panel_scale", "DARNER_PANEL_SCALE", |v| match v {
            "50" => Some("50"),
            "60" => Some("60"),
            "70" => Some("70"),
            "80" => Some("80"),
            "90" => Some("90"),
            "110" => Some("110"),
            "120" => Some("120"),
            "130" => Some("130"),
            "140" => Some("140"),
            "150" => Some("150"),
            _ => None,
        }),
        ("panel_color", "DARNER_PANEL_COLOR", |v| match v {
            "plum" => Some("plum"),
            "graphite" => Some("graphite"),
            "navy" => Some("navy"),
            "petrol" => Some("petrol"),
            "forest" => Some("forest"),
            "wine" => Some("wine"),
            "violet" => Some("violet"),
            "brown" => Some("brown"),
            "midnight" => Some("midnight"),
            _ => None,
        }),
    ];
    for (key, var, to) in vars {
        if std::env::var_os(var).is_some() {
            continue;
        }
        if let Some(to) = value(key).as_deref().and_then(to) {
            // SAFETY: at the start, before any thread of ours reads the environment.
            unsafe { std::env::set_var(var, to) };
            darner_hle::settings::set_by_menu(var);
            println!("settings       menu: {var}={to}");
        }
    }
    // F1 > Frame generation and Display and info: Darner's rows the base had not.
    crate::display_rows::apply(&value, &settings);
    controls_choices(&value);
    // F1 ReBAR (Darner's default: off until the player turns it on). Off, the
    // layer makes no card memory the CPU maps (`DARNER_GPU_UPLOAD=0`).
    if std::env::var_os("DARNER_GPU_UPLOAD").is_none() && rebar_off(value("rebar").as_deref()) {
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::set_var("DARNER_GPU_UPLOAD", "0") };
        darner_hle::settings::set_by_menu("DARNER_GPU_UPLOAD");
        println!("settings       menu: DARNER_GPU_UPLOAD=0 (ReBAR off; on in F1 > Memory)");
    }
    // F1 > Memory's rows Darner had (`memory_choice`), where the environment sets none.
    for (key, var) in MEMORY_ROWS {
        if std::env::var_os(var).is_some() {
            continue;
        }
        if let Some(to) = value(key).as_deref().and_then(|v| memory_choice(key, v)) {
            // SAFETY: at the start, before any thread of ours reads the environment.
            unsafe { std::env::set_var(var, to) };
            darner_hle::settings::set_by_menu(var);
            println!("settings       menu: {var}={to}");
        }
    }
    // Darner's `DARNER_TEXTURE_QUALITY` sets F1 > Memory > Texture quality,
    // which is the base's texture detail (`DARNER_TEXTURE_DETAIL`, levels down).
    if std::env::var_os("DARNER_TEXTURE_DETAIL").is_none()
        && let Some(levels) = texture_quality_levels(std::env::var("DARNER_TEXTURE_QUALITY").ok().as_deref())
    {
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::set_var("DARNER_TEXTURE_DETAIL", levels) };
        println!("settings       DARNER_TEXTURE_QUALITY: DARNER_TEXTURE_DETAIL={levels}");
    }

    let budget = |key: &str| value(key).and_then(|v| crate::parse_budget_mb(&v).ok());
    // The card's budget: the command line's, else Darner's `DARNER_VRAM_BUDGET_MB`
    // (at least 2048), else F1 > Memory > VRAM limit.
    let vram = darner_gpu::smallcard::vram_budget_mb(std::env::var("DARNER_VRAM_BUDGET_MB").ok().as_deref());
    (stream.or_else(|| budget("stream_budget")), card.or(vram).or_else(|| budget("card_budget")))
}

/// Darner's `DARNER_TEXTURE_QUALITY` as the base's texture detail, levels
/// down: `full` 0, `high`, `medium` and `half` 1, `low` 2 (Darner cut by
/// texture size; the base drops every streamed texture alike).
fn texture_quality_levels(value: Option<&str>) -> Option<&'static str> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "full" => Some("0"),
        "high" | "medium" | "half" => Some("1"),
        "low" => Some("2"),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn darners_texture_quality_maps_to_levels_down() {
    assert_eq!(texture_quality_levels(None), None);
    assert_eq!(texture_quality_levels(Some("")), None);
    assert_eq!(texture_quality_levels(Some("Full")), Some("0"));
    assert_eq!(texture_quality_levels(Some("high")), Some("1"));
    assert_eq!(texture_quality_levels(Some("half")), Some("1"));
    assert_eq!(texture_quality_levels(Some(" low ")), Some("2"));
}

/// F1 > Memory's start rows from Darner and the variable each sets
/// (`darner_hle::settings` `extra::STARTS`).
const MEMORY_ROWS: [(&str, &str); 5] = [
    ("wc_no_back", "DARNER_WC_NO_BACK"),
    ("texture_no_wait", "DARNER_TEXTURE_NO_WAIT"),
    ("ram_trim", "DARNER_RAM_TRIM"),
    ("pipeline_release", "DARNER_PIPELINE_RELEASE"),
    ("audio_heap_lock", "DARNER_AUDIO_HEAP_LOCK"),
];

/// The variable's value for F1 > Memory's row `key` kept as `kept`; `None`
/// for the default (nothing set: the layer's default is Darner's).
fn memory_choice(key: &str, kept: &str) -> Option<&'static str> {
    match (key, kept.trim()) {
        ("wc_no_back" | "texture_no_wait" | "pipeline_release", "0") => Some("0"),
        ("ram_trim", "soft") => Some("soft"),
        ("ram_trim", "whole") => Some("whole"),
        ("ram_trim", "off") => Some("off"),
        ("audio_heap_lock", "1") => Some("1"),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn memory_rows_set_only_what_differs_from_darners_defaults() {
    assert_eq!(memory_choice("wc_no_back", "0"), Some("0"));
    assert_eq!(memory_choice("wc_no_back", "1"), None);
    assert_eq!(memory_choice("texture_no_wait", "0"), Some("0"));
    assert_eq!(memory_choice("pipeline_release", " 0 "), Some("0"));
    assert_eq!(memory_choice("ram_trim", "driver-cache"), None);
    assert_eq!(memory_choice("ram_trim", "soft"), Some("soft"));
    assert_eq!(memory_choice("ram_trim", "whole"), Some("whole"));
    assert_eq!(memory_choice("ram_trim", "off"), Some("off"));
    assert_eq!(memory_choice("audio_heap_lock", "1"), Some("1"));
    assert_eq!(memory_choice("audio_heap_lock", "0"), None);
    assert_eq!(memory_choice("unknown", "1"), None);
}

/// A start that names no console: Darner's Series S profile on a card of 8 GB
/// or less, else a Series X (`darner_gpu::smallcard`).
/// The primary monitor's mode, in pixels (not scaled by the DPI).
#[cfg(windows)]
fn monitor_size() -> Option<(u32, u32)> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    // SAFETY: plain data.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    // SAFETY: the primary display (null name) into a sized structure.
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0;
    (ok && mode.dmPelsWidth > 0 && mode.dmPelsHeight > 0).then_some((mode.dmPelsWidth, mode.dmPelsHeight))
}

#[cfg(not(windows))]
fn monitor_size() -> Option<(u32, u32)> {
    None
}

fn console_by_card() -> Console {
    let (series_s, mb) = darner_gpu::smallcard::console_for_card();
    match mb {
        Some(mb) if series_s => {
            println!("console        Series S: the card has {mb} MB, 8 GB or less (F1 > Picture > Console chooses another)");
            Console::SeriesS
        }
        _ => Console::SeriesX,
    }
}
/// `DARNER_TITLE_WATCHDOG=0`: the title's watchdog is told to quit. It ends
/// the process when its heartbeat has not changed for 30 one-second ticks,
/// by writing to address 0 (`+0x23cf683`, which reads as a crash); darner
/// feeds the heartbeat while a draw waits for its pipeline, but a stall
/// elsewhere (stream-in, a long driver call) still trips it. In
/// Darner every run on an RTX 5060 Laptop that ended at
/// `+0x23cf683` had stood 30 s with its frames stopped first. The flag is
/// set again every half second, as the title may clear it while it starts.
/// Off by default: with it a real hang stays a hang instead of ending.
struct QuietTitleWatchdog {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for QuietTitleWatchdog {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(worker) = self.worker.take() {
            // Wake the worker immediately; joining guarantees it can no longer
            // touch the mapped image when run returns and drops it.
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

fn quiet_title_watchdog(base: usize, hash: &blake3::Hash) -> Option<QuietTitleWatchdog> {
    if !std::env::var("DARNER_TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "0") {
        return None;
    }
    let Some(flag) = darner_loader::watchdog_quit_flag(base, hash) else {
        eprintln!(
            "DARNER_TITLE_WATCHDOG=0: the title's watchdog is not where it is in 1.0.2.1; left alone"
        );
        return None;
    };
    eprintln!("DARNER_TITLE_WATCHDOG=0: the title's 30 s watchdog is told to quit");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker_stop = std::sync::Arc::clone(&stop);
    let worker = std::thread::Builder::new()
        .name("darner-watchdog-off".to_owned())
        .spawn(move || {
            // SAFETY: the guard joins this worker before the mapped image is
            // dropped, so this writable byte remains valid for the worker's life.
            let byte = unsafe { &*(flag as *const std::sync::atomic::AtomicU8) };
            while !worker_stop.load(std::sync::atomic::Ordering::Acquire) {
                byte.fetch_or(1, std::sync::atomic::Ordering::SeqCst);
                std::thread::park_timeout(std::time::Duration::from_millis(500));
            }
        });
    match worker {
        Ok(worker) => Some(QuietTitleWatchdog {
            stop,
            worker: Some(worker),
        }),
        Err(error) => {
            eprintln!(
                "DARNER_TITLE_WATCHDOG=0: the title's watchdog could not be told to quit: {error}"
            );
            None
        }
    }
}

#[cfg(test)]
mod controls_menu_tests {
    use super::controls_menu_vars;

    #[test]
    fn only_values_off_the_default_become_variables() {
        let kept = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
        };
        assert!(controls_menu_vars(&kept(&[])).is_empty());
        let all = kept(&[
            ("mouse_capture", "0"),
            ("menu_mouse", "0"),
            ("bindings_only", "1"),
            ("wheel_hold", "1"),
            ("wheel_sensitivity", "0.012"),
            ("map_drag_sensitivity", "5"),
            ("native_mouse", "0"),
            ("map_key_speed", "0.25"),
            ("english_keyboard", "1"),
            ("generic_pads", "0"),
            ("hid_pads", "0"),
        ]);
        let vars: Vec<(&str, String)> = controls_menu_vars(&all).into_iter().map(|(_, var, to)| (var, to)).collect();
        assert_eq!(
            vars,
            [
                ("DARNER_MOUSE_CAPTURE", "0".to_owned()),
                ("DARNER_MENU_MOUSE", "0".to_owned()),
                ("DARNER_BINDINGS_ONLY", "1".to_owned()),
                ("DARNER_WHEEL_HOLD", "1".to_owned()),
                ("DARNER_WHEEL_SENS", "0.012".to_owned()),
                ("DARNER_MAP_DRAG_SENS", "5".to_owned()),
                ("DARNER_NATIVE_MOUSE", "0".to_owned()),
                ("DARNER_KEY_STICK_MENU", "0.25".to_owned()),
                ("DARNER_IME_ENGLISH", "1".to_owned()),
                ("DARNER_GENERIC_PADS", "0".to_owned()),
                ("DARNER_HID_PADS", "0".to_owned()),
            ]
        );
        // The defaults, and values the rows do not have, set nothing.
        let defaults = kept(&[
            ("mouse_capture", "1"), ("map_key_speed", "9"), ("english_keyboard", "0"), ("hid_pads", "1"),
            ("menu_mouse", "1"), ("bindings_only", "0"), ("wheel_hold", "0"),
            ("wheel_sensitivity", "0.008"), ("map_drag_sensitivity", "2.5"),
        ]);
        assert!(controls_menu_vars(&defaults).is_empty());
    }
}

#[cfg(test)]
mod quiet_title_watchdog_tests {
    use super::QuietTitleWatchdog;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn dropping_the_guard_stops_and_joins_its_worker() {
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_finished = Arc::clone(&finished);
        let worker = std::thread::spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                std::thread::park();
            }
            worker_finished.store(true, Ordering::Release);
        });

        drop(QuietTitleWatchdog {
            stop,
            worker: Some(worker),
        });
        assert!(finished.load(Ordering::Acquire));
    }
}

/// The folder of the title's executable, its drive G:. A bare file name (`darner run
/// game.exe` typed in the game's folder) has an empty parent, not none: that would map
/// G: to no folder at all, and the title, missing `G:\\appdata0.rpf`, stops at start.
fn title_dir_of(exe: &Path) -> &Path {
    exe.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

#[cfg(test)]
#[test]
fn a_bare_exe_name_is_in_the_folder_it_is_started_from() {
    assert_eq!(title_dir_of(Path::new("game.exe")), Path::new("."));
    assert_eq!(title_dir_of(Path::new(r"C:\Games\X\game.exe")), Path::new(r"C:\Games\X"));
    assert_eq!(title_dir_of(Path::new(r".\game.exe")), Path::new("."));
}
