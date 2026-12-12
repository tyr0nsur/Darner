//! The new look's rows for what the layer reads at its start from
//! elsewhere than the settings file: the start options kept in the menu's
//! own file (read by `darner run` before the title starts, the environment
//! and the command line going first), the mouse and camera lines of
//! `controls.ini` (read by `crate::modules::gameinput`), and NVIDIA's
//! shader heap (read at the start, set by `darner nv-profile` as
//! Administrator).

use std::sync::Mutex;

use super::State;
use super::menu;
use crate::modules::gameinput::mouse;

/// Where a start option is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Store {
    /// The menu's own file, by its key.
    Menu,
    /// `controls.ini`, by its key.
    Controls,
}

/// A row the layer takes at its next start.
pub(super) struct Start {
    pub(super) key: &'static str,
    pub(super) store: Store,
    /// Its values as kept and the message key of each one's name (or the
    /// name itself when it has no key); the first is the default.
    pub(super) values: &'static [(&'static str, &'static str)],
    /// The variable or option of the command line that goes first.
    pub(super) first: Option<&'static str>,
}

const OFF_ON: &[(&str, &str)] = &[("0", "menu.choice.off"), ("1", "menu.choice.on")];

/// The preload's worker counts the menu offers, auto first.
pub const PRELOAD_WORKERS: &[(&str, &str)] = &[
    ("", "menu.choice.auto"),
    ("1", "1"),
    ("2", "2"),
    ("4", "4"),
    ("6", "6"),
    ("8", "8"),
    ("12", "12"),
    ("16", "16"),
    ("24", "24"),
    ("32", "32"),
];
const ON_OFF: &[(&str, &str)] = &[("1", "menu.choice.on"), ("0", "menu.choice.off")];

/// A part of the stats panel: shown (the default) or hidden.
const SHOWN_HIDDEN: &[(&str, &str)] = &[("1", "look.value.shown"), ("0", "look.value.hidden")];
/// Darner's stages of a renderer switch (F1 > Advanced): 2 first, its default.
const STAGES: &[(&str, &str)] = &[("2", "2"), ("1", "1"), ("0", "look.advanced.stage_off")];

/// MAP KEY SPEED's values (`DARNER_KEY_STICK_MENU`): the default (0.5) first.
pub const MAP_KEY_SPEEDS: &[(&str, &str)] = &[
    ("", "look.map_key_speed.default"),
    ("0.25", "0.25"),
    ("0.4", "0.4"),
    ("0.75", "0.75"),
    ("1", "look.map_key_speed.full"),
];

/// Darner's PRESETS row (`super::picture`): CUSTOM, then from the most
/// frames to the best picture.
const PICTURE_PRESETS: &[(&str, &str)] = &[
    ("custom", "look.start.picture_preset.custom"),
    ("ultra", "look.start.picture_preset.ultra"),
    ("low", "look.start.picture_preset.low"),
    ("medium", "look.start.picture_preset.medium"),
    ("high", "look.start.picture_preset.high"),
    ("veryhigh", "look.start.picture_preset.veryhigh"),
    ("max", "look.start.picture_preset.max"),
];

/// Darner's TEXTURE LOD BIAS values (`darner_gpu::mip_bias`): off (the
/// title's own), NVIDIA's advice for the upscaler, its softer form, or an
/// offset.
const MIP_BIASES: &[(&str, &str)] = &[
    ("", "menu.choice.off"),
    ("auto", "look.start.mip_bias.auto"),
    ("auto-soft", "look.start.mip_bias.auto_soft"),
    ("-3", "-3.00"),
    ("-2.75", "-2.75"),
    ("-2.5", "-2.50"),
    ("-2.25", "-2.25"),
    ("-2", "-2.00"),
    ("-1.75", "-1.75"),
    ("-1.5", "-1.50"),
    ("-1.25", "-1.25"),
    ("-1", "-1.00"),
    ("-0.75", "-0.75"),
    ("-0.5", "-0.50"),
    ("-0.25", "-0.25"),
    ("0", "0.00"),
    ("0.25", "+0.25"),
    ("0.5", "+0.50"),
    ("0.75", "+0.75"),
    ("1", "+1.00"),
];

/// Darner's SCREEN EFFECTS rows: the effect shown (`1`) or left out (`0`,
/// as Darner's play defaults have each); `darner run` sets the effect's
/// `DARNER_NO_...` switch from it.
const EFFECT: &[(&str, &str)] = &[("0", "menu.choice.off"), ("1", "menu.choice.on")];

/// Every start option, by its key in `LAYOUT` (`+key`).
pub(super) const STARTS: &[Start] = &[
    Start {
        key: "vehicle_auto_center",
        store: Store::Controls,
        values: &[("1", "menu.choice.on"), ("auto", "menu.choice.auto"), ("0", "menu.choice.off")],
        first: Some("DARNER_VEHICLE_AUTO_CENTER"),
    },
    Start {
        key: "sensitivity",
        store: Store::Controls,
        values: &[("1", "1"), ("0.25", "0.25"), ("0.5", "0.5"), ("0.75", "0.75"), ("1.25", "1.25"), ("1.5", "1.5"), ("2", "2"), ("3", "3")],
        first: Some("DARNER_MOUSE_SENS"),
    },
    Start { key: "invert_y", store: Store::Controls, values: OFF_ON, first: Some("DARNER_MOUSE_INVERT_Y") },
    Start { key: "wheel_invert", store: Store::Controls, values: OFF_ON, first: Some("DARNER_WHEEL_SCROLL_INVERT") },
    Start {
        key: "lmb_melee",
        store: Store::Controls,
        values: &[("0", "menu.choice.off"), ("b", "B"), ("x", "X"), ("1", "X + RT")],
        first: Some("DARNER_LMB_MELEE"),
    },
    Start {
        key: "controls",
        store: Store::Menu,
        values: &[
            ("auto", "menu.choice.auto"),
            ("mnk", "look.controls.mnk"),
            ("pad", "look.controls.pad"),
            // Darner's DUALSENSE (NATIVE): pads only, PlayStation pads read
            // beside XInput's and their prompts (`darner run`).
            ("dualsense", "look.controls.dualsense"),
        ],
        first: Some("DARNER_CONTROLS"),
    },
    Start {
        key: "prompts",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("xbox", "Xbox"), ("playstation", "PlayStation"), ("keys", "look.prompts.keys")],
        first: Some("DARNER_PROMPTS"),
    },
    Start {
        key: "ds_triggers",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("DARNER_DS_TRIGGERS"),
    },
    Start {
        key: "ds_trigger_strength",
        store: Store::Menu,
        values: &[
            ("strong", "look.intensity.strong"),
            ("medium", "look.intensity.medium"),
            ("weak", "look.intensity.weak"),
            ("off", "menu.choice.off"),
        ],
        first: Some("DARNER_DS_TRIGGER_STRENGTH"),
    },
    Start {
        key: "ds_lightbar",
        store: Store::Menu,
        values: &[
            ("dynamic", "look.lightbar.dynamic"),
            ("off", "menu.choice.off"),
            ("blue", "look.lightbar.blue"),
            ("red", "look.lightbar.red"),
            ("amber", "look.lightbar.amber"),
            ("magenta", "look.lightbar.magenta"),
            ("white", "look.lightbar.white"),
        ],
        first: Some("DARNER_DS_LIGHTBAR"),
    },
    Start {
        key: "ds_haptics",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("DARNER_DS_HAPTICS"),
    },
    Start {
        key: "haptics_gain",
        store: Store::Menu,
        values: &[
            ("8", "+8 dB"),
            ("0", "0 dB"),
            ("4", "+4 dB"),
            ("6", "+6 dB"),
            ("10", "+10 dB"),
            ("12", "+12 dB"),
            ("14", "+14 dB"),
        ],
        first: Some("DARNER_HAPTICS_GAIN_DB"),
    },
    Start { key: "mfg_unlocker", store: Store::Menu, values: OFF_ON, first: Some("DARNER_MFG_UNLOCKER") },
    Start {
        key: "fg_backend",
        store: Store::Menu,
        values: &[("ngx", "look.fg_backend.darner"), ("streamline", "Streamline")],
        first: Some("DARNER_FG_BACKEND"),
    },
    Start {
        key: "perf_overlay",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("mini", "look.perf.small"), ("1", "look.perf.medium")],
        first: Some("DARNER_PERF_OVERLAY"),
    },
    Start { key: "advisor", store: Store::Menu, values: ON_OFF, first: Some("DARNER_NO_ADVISOR") },
    Start {
        key: "panel_shown",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("mini", "look.perf.small"), ("1", "look.perf.medium")],
        first: None,
    },
    Start {
        key: "panel_scale",
        store: Store::Menu,
        values: &[("50", "50%"), ("60", "60%"), ("70", "70%"), ("80", "80%"), ("90", "90%"), ("100", "100%"), ("110", "110%"), ("120", "120%"), ("130", "130%"), ("140", "140%"), ("150", "150%")],
        first: Some("DARNER_PANEL_SCALE"),
    },
    Start {
        key: "panel_corner",
        store: Store::Menu,
        values: &[
            ("top-left", "look.corner.top_left"),
            ("top-right", "look.corner.top_right"),
            ("bottom-left", "look.corner.bottom_left"),
            ("bottom-right", "look.corner.bottom_right"),
        ],
        first: Some("DARNER_PANEL_CORNER"),
    },
    Start {
        key: "panel_opacity",
        store: Store::Menu,
        values: &[("50", "50%"), ("0", "0%"), ("25", "25%"), ("75", "75%"), ("100", "100%")],
        first: Some("DARNER_PANEL_OPACITY"),
    },
    Start {
        key: "panel_color",
        store: Store::Menu,
        values: &[("black", "look.color.black"), ("plum", "look.color.plum"), ("graphite", "look.color.graphite"), ("navy", "look.color.navy"), ("petrol", "look.color.petrol"), ("forest", "look.color.forest"), ("wine", "look.color.wine"), ("violet", "look.color.violet"), ("brown", "look.color.brown"), ("midnight", "look.color.midnight")],
        first: Some("DARNER_PANEL_COLOR"),
    },
    Start { key: "panel_small_detail", store: Store::Menu, values: ON_OFF, first: Some("DARNER_PANEL_SMALL_DETAIL") },
    Start {
        key: "display_mode",
        store: Store::Menu,
        values: &[("windowed", "look.display.windowed"), ("borderless", "look.display.borderless")],
        first: Some("DARNER_DISPLAY_MODE"),
    },
    Start { key: "stretch", store: Store::Menu, values: OFF_ON, first: Some("DARNER_STRETCH") },
    // Darner F1 rows whose code the base already has.
    Start {
        key: "dlss_preset",
        store: Store::Menu,
        values: &[("default", "look.dlss_preset.default"), ("k", "K"), ("j", "J"), ("m", "M"), ("l", "L")],
        first: Some("DARNER_DLSS_PRESET"),
    },
    Start { key: "hdr", store: Store::Menu, values: OFF_ON, first: Some("DARNER_HDR") },
    // ReBAR: card memory the CPU writes straight into (`GPU_UPLOAD` heaps or
    // NVAPI CPU-visible memory). Off by default, as Darner ships it.
    Start { key: "rebar", store: Store::Menu, values: OFF_ON, first: Some("DARNER_GPU_UPLOAD") },
    Start {
        key: "skip_intro",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("1", "look.skip_intro.once"), ("all", "look.skip_intro.all")],
        first: Some("DARNER_SKIP_BINK"),
    },
    Start {
        key: "dark_title",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("DARNER_DARK_TITLE"),
    },
    Start { key: "map_drag_invert", store: Store::Menu, values: OFF_ON, first: Some("DARNER_MAP_DRAG_INVERT") },
    Start {
        key: "dualsense",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("1", "menu.choice.on"), ("0", "menu.choice.off")],
        first: Some("DARNER_DUALSENSE"),
    },
    Start {
        key: "stream_budget",
        store: Store::Menu,
        values: &[("", "menu.value.default"), ("2000", "2000 MB"), ("3000", "3000 MB"), ("4000", "4000 MB"), ("5000", "5000 MB"), ("6000", "6000 MB")],
        first: Some("--stream-budget"),
    },
    Start {
        key: "card_budget",
        store: Store::Menu,
        values: &[("", "menu.value.default"), ("4096", "4096 MB"), ("6144", "6144 MB"), ("8192", "8192 MB"), ("10240", "10240 MB"), ("12288", "12288 MB")],
        first: Some("--card-budget"),
    },
    // Darner's F1 > Memory rows (CARRY.md row 2 and the Memory tab). Each
    // keeps Darner's variable and default; `apps/darner` `run::menu_choices`
    // hands a kept value on. Rows in [`NOT_IN_BUILD`] are shown dimmed.
    Start { key: "wc_no_back", store: Store::Menu, values: ON_OFF, first: Some("DARNER_WC_NO_BACK") },
    Start {
        key: "inplace_view",
        store: Store::Menu,
        values: &[("0", "look.inplace_view.off"), ("1", "look.inplace_view.part"), ("2", "look.inplace_view.buffers")],
        first: Some("DARNER_INPLACE_VIEW"),
    },
    Start { key: "soft_views", store: Store::Menu, values: ON_OFF, first: Some("DARNER_SOFT_VIEWS") },
    Start { key: "texture_no_wait", store: Store::Menu, values: ON_OFF, first: Some("DARNER_TEXTURE_NO_WAIT") },
    Start {
        key: "texture_pass_budget",
        store: Store::Menu,
        values: &[("auto", "menu.choice.auto"), ("8", "8 ms"), ("16", "16 ms")],
        first: Some("DARNER_TEXSPK_PASS_MS"),
    },
    Start {
        key: "ram_trim",
        store: Store::Menu,
        values: &[
            ("driver-cache", "look.ram_trim.driver_cache"),
            ("soft", "look.ram_trim.soft"),
            ("whole", "look.ram_trim.whole"),
            ("off", "menu.choice.off"),
        ],
        first: Some("DARNER_RAM_TRIM"),
    },
    Start { key: "pipeline_release", store: Store::Menu, values: ON_OFF, first: Some("DARNER_PIPELINE_RELEASE") },
    Start { key: "audio_heap_lock", store: Store::Menu, values: OFF_ON, first: Some("DARNER_AUDIO_HEAP_LOCK") },
    // Darner's PRECOMPILE WORKERS (Tools): the workers of the next shader preload
    // (`darner preload`, `DARNER_PRELOAD_JOBS`); auto is each step's own default.
    Start { key: "preload_workers", store: Store::Menu, values: PRELOAD_WORKERS, first: Some("DARNER_PRELOAD_JOBS") },
    // Darner's F1 Lighting rows and its ray tracing rows (`super::lighting`).
    Start { key: "light_estimate", store: Store::Menu, values: super::lighting::LIGHT_ESTIMATE, first: Some("DARNER_AMBIENT") },
    Start { key: "shadow_lift", store: Store::Menu, values: super::lighting::SHADOW_LIFT, first: Some("DARNER_SHADOW_LIFT") },
    Start { key: "neutral_probe", store: Store::Menu, values: super::lighting::NEUTRAL_PROBE, first: Some("DARNER_PROBE_NEUTRAL") },
    Start { key: "reflection_estimate", store: Store::Menu, values: OFF_ON, first: Some("DARNER_AMBIENT_SPECULAR") },
    Start { key: "fog_cap", store: Store::Menu, values: super::lighting::FOG_CAP, first: Some("DARNER_AMBIENT_AIR") },
    Start { key: "water_light", store: Store::Menu, values: ON_OFF, first: Some("DARNER_WATER_LIGHT") },
    Start { key: "leave_out", store: Store::Menu, values: super::lighting::LEAVE_OUT, first: Some("DARNER_LEAVE_OUT") },
    Start { key: "distant_rt_shadows", store: Store::Menu, values: ON_OFF, first: Some("DARNER_DISTANT_RT_SHADOWS") },
    Start { key: "repainted_textures", store: Store::Menu, values: super::lighting::REPAINTED, first: None },
    Start { key: "chroma_scrub", store: Store::Menu, values: OFF_ON, first: Some("DARNER_AMBIENT_CHROMA_SCRUB") },
    Start { key: "mirror_light", store: Store::Menu, values: super::lighting::MIRROR_LIGHT, first: Some("DARNER_MIRROR_AMBIENT") },
    Start { key: "ray_tracing", store: Store::Menu, values: super::lighting::RAY_TRACING, first: Some("DARNER_MENU_RT") },
    Start { key: "hw_rt_host", store: Store::Menu, values: super::lighting::HW_RT_HOST, first: None },
    Start { key: "hw_rt_positions", store: Store::Menu, values: super::lighting::HW_RT_POSITIONS, first: None },
    Start { key: "hw_rt_compact", store: Store::Menu, values: super::lighting::HW_RT_COMPACT, first: None },
    // Darner's F1 > Frame generation and Display and info rows the base had not
    // (`darner run` sets their variables: `apps/darner/src/display_rows.rs`).
    Start { key: "fsr4_int8", store: Store::Menu, values: OFF_ON, first: Some("DARNER_FSR4_INT8") },
    Start { key: "movie_gate", store: Store::Menu, values: OFF_ON, first: Some("DARNER_MOVIE_GATE") },
    Start { key: "force_mfg_rtx40", store: Store::Menu, values: OFF_ON, first: Some("DARNER_FORCE_MFG_RTX40") },
    Start { key: "what_limits_fps", store: Store::Menu, values: OFF_ON, first: Some("DARNER_ADVISOR") },
    Start { key: "fps_line", store: Store::Menu, values: ON_OFF, first: Some("DARNER_FPS_LINE") },
    // Darner's Stats rows: what the panel (F3) shows, at once (`DARNER_PANEL_*`).
    Start {
        key: "stats_see",
        store: Store::Menu,
        values: &[("", "look.stats_see.default"), ("25", "25%"), ("50", "50%"), ("75", "75%"), ("100", "100%")],
        first: Some("DARNER_PANEL_SEE"),
    },
    Start { key: "stats_fps", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_FPS") },
    Start { key: "stats_game", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_GAME") },
    Start { key: "stats_picture", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_PICTURE") },
    Start { key: "stats_gpu", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_GPU") },
    Start { key: "stats_memory", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_MEMORY") },
    Start { key: "stats_cpu", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_CPU") },
    Start { key: "stats_specs", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_SPECS") },
    Start { key: "stats_graphs", store: Store::Menu, values: SHOWN_HIDDEN, first: Some("DARNER_PANEL_GRAPHS") },
    Start { key: "stats_cost", store: Store::Menu, values: OFF_ON, first: Some("DARNER_PANEL_COST") },
    Start { key: "tearing", store: Store::Menu, values: ON_OFF, first: Some("DARNER_TEARING") },
    Start {
        key: "pace",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("auto", "menu.choice.auto"), ("1", "look.pace.1"), ("2", "look.pace.2"), ("4", "look.pace.4")],
        first: Some("DARNER_PACE"),
    },
    Start { key: "keep_awake", store: Store::Menu, values: ON_OFF, first: Some("DARNER_KEEP_AWAKE") },
    Start {
        key: "pause_idle",
        store: Store::Menu,
        values: &[("0", "menu.choice.off"), ("60", "look.pause_idle.60"), ("300", "look.pause_idle.300")],
        first: Some("DARNER_PAUSE_IDLE_SECS"),
    },
    Start { key: "skip_start", store: Store::Menu, values: OFF_ON, first: Some("DARNER_SKIP_START") },
    Start {
        key: "dsp_gain",
        store: Store::Menu,
        values: &[("1", "look.dsp_gain.default"), ("1.5", "1.5"), ("2", "2"), ("3", "3"), ("4", "4")],
        first: Some("DARNER_DSP_GAIN"),
    },
    // Darner's Controls rows (its F1 menu): MOUSE CAPTURE, DIRECT MOUSE AIM,
    // MAP KEY SPEED (live), ENGLISH KEYBOARD, OTHER CONTROLLERS and STADIA
    // CONTROLLER. `darner run` hands each to the next start as its variable.
    Start { key: "mouse_capture", store: Store::Menu, values: ON_OFF, first: Some("DARNER_MOUSE_CAPTURE") },
    Start { key: "menu_mouse", store: Store::Menu, values: ON_OFF, first: Some("DARNER_MENU_MOUSE") },
    Start { key: "bindings_only", store: Store::Menu, values: OFF_ON, first: Some("DARNER_BINDINGS_ONLY") },
    Start { key: "wheel_hold", store: Store::Menu, values: OFF_ON, first: Some("DARNER_WHEEL_HOLD") },
    Start { key: "wheel_sensitivity", store: Store::Menu,
        values: &[("0.008", "0.008"), ("0.004", "0.004"), ("0.012", "0.012"), ("0.016", "0.016"), ("0.024", "0.024")],
        first: Some("DARNER_WHEEL_SENS") },
    Start { key: "map_drag_sensitivity", store: Store::Menu,
        values: &[("2.5", "2.5"), ("0.5", "0.5"), ("1", "1"), ("5", "5"), ("10", "10")],
        first: Some("DARNER_MAP_DRAG_SENS") },
    Start { key: "native_mouse", store: Store::Menu, values: ON_OFF, first: Some("DARNER_NATIVE_MOUSE") },
    Start { key: "map_key_speed", store: Store::Menu, values: MAP_KEY_SPEEDS, first: Some("DARNER_KEY_STICK_MENU") },
    Start { key: "english_keyboard", store: Store::Menu, values: OFF_ON, first: Some("DARNER_IME_ENGLISH") },
    Start { key: "generic_pads", store: Store::Menu, values: ON_OFF, first: Some("DARNER_GENERIC_PADS") },
    Start { key: "hid_pads", store: Store::Menu, values: ON_OFF, first: Some("DARNER_HID_PADS") },
    // Darner's Picture rows (`super::picture`).
    Start { key: "picture_preset", store: Store::Menu, values: PICTURE_PRESETS, first: None },
    Start {
        key: "aspect_ratio",
        store: Store::Menu,
        values: &[
            ("16:9", "16:9"),
            ("16:10", "16:10 (2304 × 1440)"),
            ("21:9", "21:9 (3440 × 1440)"),
            ("32:9", "32:9 (5120 × 1440)"),
            ("4:3", "4:3 (1920 × 1440)"),
        ],
        first: Some("DARNER_ASPECT"),
    },
    Start {
        key: "adapter",
        store: Store::Menu,
        values: &[
            ("", "menu.choice.auto"),
            ("#1", "look.start.adapter.card1"),
            ("#2", "look.start.adapter.card2"),
            ("#3", "look.start.adapter.card3"),
            ("#4", "look.start.adapter.card4"),
        ],
        first: Some("DARNER_ADAPTER"),
    },
    Start {
        key: "sharpener",
        store: Store::Menu,
        values: &[("nis", "NIS"), ("cas", "CAS"), ("rcas", "RCAS")],
        first: Some("DARNER_SHARPENER"),
    },
    Start { key: "mip_bias", store: Store::Menu, values: MIP_BIASES, first: Some("DARNER_MIP_BIAS") },
    // Darner's Screen effects rows (`darner_loader::title_patch`, `darner_loader::weather`,
    // `darner_shader::emit` postfx).
    Start { key: "vignette", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_VIGNETTE") },
    Start { key: "aim_vignette", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_AIM_VIGNETTE") },
    Start { key: "screen_gradient", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_SCREEN_GRADIENT") },
    Start { key: "screen_overlay", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_SCREEN_OVERLAY") },
    Start { key: "lens_flare", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_LENS_FLARE") },
    Start { key: "depth_of_field", store: Store::Menu, values: EFFECT, first: Some("DARNER_NO_DOF") },
    // Shown by default, unlike the rows above: off (`DARNER_NO_HEAT_HAZE=1`) leaves out the
    // shimmer alone, where the Lighting tab's `leave_out` also skips the heap defrag.
    Start { key: "heat_haze", store: Store::Menu, values: ON_OFF, first: Some("DARNER_NO_HEAT_HAZE") },
    // DLSS Ray Reconstruction (`DARNER_RR=1`): off by default, at the next start.
    Start { key: "ray_reconstruction", store: Store::Menu, values: OFF_ON, first: Some("DARNER_RR") },
    // Its model (`DARNER_RR_PRESET`): NGX's own pick by default, or the transformer presets D and E.
    Start {
        key: "rr_preset",
        store: Store::Menu,
        values: &[("", "menu.choice.auto"), ("d", "D"), ("e", "E")],
        first: Some("DARNER_RR_PRESET"),
    },
    Start {
        key: "weather",
        store: Store::Menu,
        values: &[("game", "look.start.weather.game"), ("classic", "look.start.weather.varied")],
        first: Some("DARNER_WEATHER"),
    },
    Start {
        key: "graphics_preset",
        store: Store::Menu,
        values: &[
            ("performance", "menu.choice.performance"),
            ("restore", "look.preset.performance.restore"),
        ],
        first: None,
    },
    // Darner's F1 > Advanced (for tests), in its order; `super::advanced` says
    // which work in this build and which wait for their feature (dimmed).
    // The add-ons the player owns on their console (`xstore`): off by default.
    Start { key: "dlc_owned", store: Store::Menu, values: OFF_ON, first: Some("DARNER_DLC_OWNED") },
    Start { key: "early_depth", store: Store::Menu, values: ON_OFF, first: Some("DARNER_EARLY_DEPTH") },
    Start { key: "relay", store: Store::Menu, values: STAGES, first: Some("DARNER_RELAY") },
    Start { key: "card_steps", store: Store::Menu, values: STAGES, first: Some("DARNER_CARD_STEPS") },
    Start { key: "placed_fills", store: Store::Menu, values: OFF_ON, first: Some("DARNER_PLACED_FILLS") },
    Start { key: "narrow_barriers", store: Store::Menu, values: OFF_ON, first: Some("DARNER_NARROW_BARRIERS") },
    Start { key: "indirect_batch", store: Store::Menu, values: STAGES, first: Some("DARNER_INDIRECT_BATCH") },
    // The base's card copies start at 1 MiB: its default stays (Darner's launcher sets 64).
    Start { key: "card_buffers_min_kb", store: Store::Menu, values: &[("1024", "1024"), ("64", "64")], first: Some("DARNER_CARD_BUFFERS_MIN_KB") },
    Start {
        key: "port_constants",
        store: Store::Menu,
        values: &[("", "menu.choice.auto"), ("0", "menu.choice.off"), ("1", "menu.choice.on")],
        first: Some("DARNER_PORT_CONSTANTS"),
    },
    Start { key: "thin", store: Store::Menu, values: ON_OFF, first: Some("DARNER_THIN") },
    Start { key: "join_parts", store: Store::Menu, values: &[("8", "8"), ("1", "look.advanced.join_parts_off")], first: Some("DARNER_JOIN_PARTS") },
    Start { key: "async_submit", store: Store::Menu, values: OFF_ON, first: Some("DARNER_ASYNC_SUBMIT") },
    // The base's added recording threads: its default (the most the build allows) stays.
    Start {
        key: "recording_threads",
        store: Store::Menu,
        values: &[("", "look.advanced.threads_most"), ("title", "look.advanced.threads_title"), ("6", "6"), ("7", "7"), ("8", "8")],
        first: Some("DARNER_RECORDING_THREADS"),
    },
    Start { key: "bake_flush_narrow", store: Store::Menu, values: ON_OFF, first: Some("DARNER_BAKE_FLUSH_NARROW") },
    Start { key: "rain_range", store: Store::Menu, values: ON_OFF, first: Some("DARNER_RAIN_RANGE") },
    Start { key: "record_guard", store: Store::Menu, values: ON_OFF, first: Some("DARNER_RECORD_GUARD") },
    Start { key: "skip_title_asserts", store: Store::Menu, values: OFF_ON, first: Some("DARNER_SKIP_TITLE_ASSERTS") },
];

/// Darner's rows whose feature this build does not have yet: shown dimmed,
/// not changed, with the note (a message key) that says why. PARITY.md
/// lists them.
pub(super) const NOT_IN_BUILD: &[(&str, &str)] = &[
    ("inplace_view", "look.start.inplace_view.missing"),
    ("soft_views", "look.start.soft_views.missing"),
    ("texture_pass_budget", "look.start.texture_pass_budget.missing"),
];

/// The note of a row [`NOT_IN_BUILD`] holds.
pub(super) fn not_in_build(key: &str) -> Option<&'static str> {
    NOT_IN_BUILD.iter().find(|(k, _)| *k == key).map(|(_, note)| *note)
}

pub(super) fn start(key: &str) -> Option<usize> {
    STARTS.iter().position(|s| s.key == key)
}

/// A value's name as shown.
pub(super) fn name(text: &'static str) -> &'static str {
    darner_core::i18n::lookup(text).unwrap_or(text)
}

/// The index of a start option's value as kept (0, the default, when not kept).
pub(super) fn current(s: &State, i: usize) -> usize {
    if STARTS[i].key == "graphics_preset" {
        return usize::from(performance_backup_available(s));
    }
    let o = &STARTS[i];
    if o.key == "panel_shown" {
        // (What shows now: F9 changes it too.)
        return darner_gpu::overlay::perf::size() as usize;
    }
    let kept = match o.store {
        Store::Menu => menu::value(s, o.key),
        Store::Controls => match o.key {
            "sensitivity" => {
                let current = mouse::look_sensitivity();
                return o.values.iter().enumerate().min_by(|(_, a), (_, b)| {
                    let distance = |v: &str| (current - v.parse::<f32>().unwrap_or(1.0)).abs();
                    distance(a.0).total_cmp(&distance(b.0))
                }).map_or(0, |(idx, _)| idx);
            }
            "invert_y" => return usize::from(mouse::look_invert_y()),
            "wheel_invert" => return usize::from(mouse::wheel_invert()),
            "lmb_melee" => Some(mouse::lmb_melee().ini_value().to_owned()),
            "vehicle_auto_center" => Some(mouse::vehicle_auto_center_mode().ini_value().to_owned()),
            _ => None,
        },
    };
    kept.and_then(|k| o.values.iter().position(|(v, _)| *v == k)).unwrap_or_else(|| default_of(o))
}

/// The value an option has when the file has none: the first, but for the panels' size, whose
/// default (100 %) is in the middle so that smaller sizes come before it.
fn default_of(o: &Start) -> usize {
    if o.key == "panel_scale" { o.values.iter().position(|(v, _)| *v == "100").unwrap_or(0) } else { 0 }
}

/// Whether what goes first (the environment, the command line) fixes the option.
pub(super) fn fixed(i: usize) -> bool {
    if STARTS[i].store == Store::Controls {
        // These environment values supply defaults. The controls file wins.
        return false;
    }
    match STARTS[i].first {
        Some(first) if first.starts_with("--") => std::env::args().any(|a| a == first || a.starts_with(&format!("{first}="))),
        Some(var) => std::env::var_os(var).is_some_and(|v| !v.is_empty()) && !SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).contains(&var),
        None => false,
    }
}

/// The variables `darner run` set from the menu's file (not fixed by the user).
static SET_BY_MENU: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Notes that `var` was set from the menu's file at the start.
pub fn set_by_menu(var: &'static str) {
    SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).push(var);
}

/// A start option set to its value `to` and kept.
pub(super) fn set(s: &mut State, i: usize, to: usize) {
    let o = &STARTS[i];
    let value = o.values[to].0;
    if o.key == "panel_shown" {
        // At once and not kept: the panel at the start is `perf_overlay`'s.
        darner_gpu::overlay::perf::set_size(darner_gpu::overlay::perf::Size::of(to as u32));
        println!("settings       menu: panel_shown -> {}", name(o.values[to].1));
        return;
    }
    match o.store {
        Store::Menu => menu::set_value(s, o.key, (to != default_of(o) && !value.is_empty()).then_some(value)),
        Store::Controls => {
            let saved = match o.key {
                "sensitivity" => mouse::set_sensitivity(value.parse().unwrap_or(1.0)),
                "invert_y" => mouse::set_invert_y(value == "1"),
                "wheel_invert" => mouse::set_wheel_invert(value == "1"),
                "lmb_melee" => mouse::set_lmb_melee(mouse::LmbMelee::parse(value).unwrap_or_default()),
                "vehicle_auto_center" => mouse::set_vehicle_auto_center_mode(
                    mouse::AutoCenterMode::parse(value).unwrap_or(mouse::AutoCenterMode::On)),
                _ => return,
            };
            if let Err(e) = saved {
                println!("settings       menu: controls.ini not written ({e})");
            }
            return;
        }
    }
    if super::lighting::set_live(o.key, value) {
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key.starts_with("panel_") {
        // At once: the panels read it at their next painting.
        darner_gpu::overlay::panels::set(o.key, value);
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if let Some(var) = o.key.strip_prefix("stats_").and_then(|_| o.first) {
        // At once, as in Darner: the panel reads its `DARNER_PANEL_*` switches
        // each time it is drawn.
        // SAFETY: the panel reads them through `std::env`, which holds the same
        // lock as this write; nothing outside Rust reads these variables.
        unsafe {
            if value.is_empty() {
                std::env::remove_var(var);
            } else {
                std::env::set_var(var, value);
            }
        }
        set_by_menu(var);
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "fps_line" || o.key == "what_limits_fps" {
        // At once, as in Darner (F2 toggles the advisor too).
        let on = value == "1";
        if o.key == "fps_line" {
            darner_gpu::overlay::display::set_fps_line(on);
        } else {
            darner_gpu::overlay::display::set_advisor(on);
        }
        println!("settings       menu: {} -> {}", o.key, name(o.values[to].1));
        return;
    }
    if o.key == "display_mode" {
        // Also at once, as Alt+Enter does.
        let now = darner_gpu::set_borderless(value == "borderless");
        println!("settings       menu: display_mode -> {}{}", name(o.values[to].1), if now { "" } else { " at the next start" });
        return;
    }
    if o.key == "ds_trigger_strength" {
        crate::modules::gameinput::set_dualsense_trigger_intensity(value);
        println!("settings       menu: ds_trigger_strength -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "ds_lightbar" {
        crate::modules::gameinput::set_dualsense_lightbar((value != "dynamic").then_some(value));
        println!("settings       menu: ds_lightbar -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "ds_haptics" {
        let now = crate::modules::gameinput::set_dualsense_haptics(value);
        println!(
            "settings       menu: ds_haptics -> {}{}",
            name(o.values[to].1),
            if now { "" } else { " at the next start" }
        );
        return;
    }
    if o.key == "map_key_speed" {
        // At once, as in Darner.
        crate::modules::gameinput::set_key_stick_menu(value);
        println!("settings       menu: map_key_speed -> {}", name(o.values[to].1));
        return;
    }
    if o.key == "haptics_gain" {
        if let Ok(db) = value.parse::<f32>() {
            crate::modules::gameinput::set_dualsense_haptics_gain_db(db);
        }
        println!("settings       menu: haptics_gain -> {}", name(o.values[to].1));
        return;
    }
    println!("settings       menu: {} at the next start -> {}", o.key, name(o.values[to].1));
}

/// Alt+Enter switched the window (`darner_gpu::on_alt_enter`): the display
/// mode is kept as the menu's row keeps it, so the row shows what is on the
/// screen and the next start opens in it. Nothing is kept while the
/// environment or the command line fixes the option, as it goes first at the
/// next start anyway.
pub(super) fn alt_enter_switched(s: &mut State, borderless: bool) {
    let Some(i) = STARTS.iter().position(|o| o.key == "display_mode") else {
        return;
    };
    if fixed(i) {
        return;
    }
    let o = &STARTS[i];
    let wanted = if borderless { "borderless" } else { "windowed" };
    let to = o.values.iter().position(|(v, _)| *v == wanted).unwrap_or(0);
    if current(s, i) == to {
        return;
    }
    menu::set_value(s, o.key, (to != 0).then_some(o.values[to].0));
    println!("settings       Alt+Enter: display_mode -> {} (kept for the next start)", name(o.values[to].1));
}

const PERFORMANCE_SETTINGS: &[(&str, &str)] = &[
    ("upscaler_mode", "ultra performance"),
    ("texture_detail", "2 levels down"),
];
const PERFORMANCE_BACKUP_MARKER: &str = "performance_preset_backup";

fn performance_backup_key(key: &str) -> String {
    format!("{PERFORMANCE_BACKUP_MARKER}_{key}")
}

pub(super) fn performance_backup_available(s: &State) -> bool {
    menu::value(s, PERFORMANCE_BACKUP_MARKER).as_deref() == Some("1")
}

/// Apply only the two graphics options with a documented, direct performance
/// trade-off. Save their previous values in menu_style.ini for later restore.
pub(super) fn apply_performance_preset(s: &mut State) {
    let had_backup = performance_backup_available(s);
    let targets: Vec<(usize, &str, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, value)| {
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            let opt = &s.opts[index];
            if opt.env.is_some() {
                return None;
            }
            Some((index, key, super::parse(opt.def, value)?))
        })
        .collect();

    if targets.is_empty() {
        s.menu.note = Some(darner_core::i18n::text("look.preset.performance.fixed").to_owned());
        return;
    }

    if !had_backup {
        for &(index, key, _) in &targets {
            let opt = &s.opts[index];
            let previous = opt.wanted.map_or_else(
                || "default".to_owned(),
                |i| opt.def.choices[i].text.to_owned(),
            );
            menu::set_value(s, &performance_backup_key(key), Some(&previous));
        }
        menu::set_value(s, PERFORMANCE_BACKUP_MARKER, Some("1"));
    }

    for (index, _, value) in targets {
        menu::change(s, index, value);
    }
    s.menu.note = Some(darner_core::i18n::text("look.preset.performance.applied").to_owned());
}

/// Restore the exact values captured before the first preset application.
pub(super) fn restore_performance_preset(s: &mut State) {
    if !performance_backup_available(s) {
        s.menu.note = Some(darner_core::i18n::text("look.preset.performance.no_backup").to_owned());
        return;
    }

    let previous: Vec<(usize, super::Pick)> = PERFORMANCE_SETTINGS
        .iter()
        .filter_map(|&(key, _)| {
            let value = menu::value(s, &performance_backup_key(key))?;
            let index = s.opts.iter().position(|o| o.def.key == key)?;
            Some((index, super::parse(s.opts[index].def, &value)?))
        })
        .collect();

    for (index, value) in previous {
        menu::change(s, index, value);
    }
    for &(key, _) in PERFORMANCE_SETTINGS {
        menu::set_value(s, &performance_backup_key(key), None);
    }
    menu::set_value(s, PERFORMANCE_BACKUP_MARKER, None);
    s.menu.note = Some(darner_core::i18n::text("look.preset.performance.restored").to_owned());
}

pub(super) fn toggle_performance_preset(s: &mut State) {
    if performance_backup_available(s) {
        restore_performance_preset(s);
    } else {
        apply_performance_preset(s);
    }
}

// ---------------------------------------------------------------- restart

/// Starts darner again with the same command line and ends this run. The
/// variables `darner run` set from the menu's file are left out, so the new
/// run reads that file again. False if the new run could not be started.
pub(super) fn restart() -> bool {
    restart_then(None)
}

/// F1's PRELOAD SHADERS (Darner's Tools action): keeps the list of the
/// title's pipelines, ends this run and starts darner again with
/// `DARNER_PRELOAD=1` for that start alone, which preloads every shader
/// before the title (`darner preload`, the app's `preload/start.rs`). False if
/// the new run could not be started.
pub fn restart_to_preload() -> bool {
    restart_then(Some("DARNER_PRELOAD"))
}

/// F1's CLEAR SHADER CACHE (Darner's Tools action): ends this run and starts
/// darner again with `DARNER_CLEAR_SHADERS=1` for that start alone, which
/// deletes the shaders and pipelines made so far before the title
/// (`darner clear-shaders`). False if the new run could not be started.
pub fn restart_to_clear_shaders() -> bool {
    restart_then(Some("DARNER_CLEAR_SHADERS"))
}

/// [`restart`], with `switch` set to `1` for the new start. With a switch
/// the list of the title's pipelines and the blobs still queued are written
/// first, so that the new start's preload has every pipeline of this run.
/// F1's SWITCH PROFILE: ends this run and starts darner again without the profile this run
/// plays as (`DARNER_PROFILE`), so that the start asks who plays (`crate::profiles`). False
/// if the new run could not be started.
pub fn restart_to_profiles() -> bool {
    restart_with(None, Some("DARNER_PROFILE"))
}

fn restart_then(switch: Option<&str>) -> bool {
    restart_with(switch, None)
}

/// [`restart_then`], and with `forget` that variable is not handed to the new start.
fn restart_with(switch: Option<&str>, forget: Option<&str>) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(std::env::args_os().skip(1));
    if let Some(forget) = forget {
        cmd.env_remove(forget);
    }
    for var in SET_BY_MENU.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        cmd.env_remove(var);
    }
    if let Some(switch) = switch {
        cmd.env(switch, "1");
        darner_gpu::pipeline::save_pipeline_cache();
    }
    match cmd.spawn() {
        Ok(_) => {
            println!("settings       menu: restarting{}", switch.map(|s| format!(" with {s}=1")).unwrap_or_default());
            crate::modules::gameinput::shutdown();
            darner_gpu::flush_frame_csv_on_exit();
            std::process::exit(0);
        }
        Err(e) => {
            println!("settings       menu: restart not started ({e})");
            false
        }
    }
}

// ------------------------------------------------------------ shader heap

/// NVIDIA's shader heap for darner.exe as read at the start: none if it
/// could not be read (no NVIDIA driver), else the profile's size in MiB
/// (none: the driver's default, 512).
static HEAP: Mutex<Option<Option<u32>>> = Mutex::new(None);

/// The shader heap as `darner run` read it at the start; said in the log, as
/// device-removed reports need it (the driver's 512 MiB default is a known
/// cause of 0x887A0005, #2925).
pub fn shader_heap_is(read: Option<Option<u32>>) {
    if let Some(line) = heap_line(read) {
        println!("nvidia         {line}");
    }
    *HEAP.lock().unwrap_or_else(|e| e.into_inner()) = read;
}

/// The log's line for the heap read at the start (`None`: no NVIDIA driver,
/// nothing to say).
fn heap_line(read: Option<Option<u32>>) -> Option<String> {
    Some(match read? {
        None => "shader heap: 512 MiB, the driver's default".to_owned(),
        Some(mb) => format!("shader heap: {mb} MiB, from the driver profile"),
    })
}

pub(super) fn heap() -> Option<Option<u32>> {
    *HEAP.lock().unwrap_or_else(|e| e.into_inner())
}

/// The sizes `darner nv-profile` sets.
pub(super) const HEAPS: [u32; 2] = [1024, 2048];

/// The heap's size asked of `darner nv-profile` in this run, if any.
static ASKED: Mutex<Option<u32>> = Mutex::new(None);

pub(super) fn asked() -> Option<u32> {
    *ASKED.lock().unwrap_or_else(|e| e.into_inner())
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        verb: *const u16,
        file: *const u16,
        params: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}

/// Runs `darner nv-profile --mb <mb>` as Administrator (Windows asks first)
/// for darner.exe and the title's executable. True if it was started.
pub(super) fn set_heap(mb: u32) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut params = format!("nv-profile --mb {mb}");
    // `darner run <title exe> ...`: the title's executable by its name.
    if let Some(title) = std::env::args().nth(2).as_deref().and_then(|a| std::path::Path::new(a).file_name().map(|n| n.to_string_lossy().into_owned()))
        && title.to_ascii_lowercase().ends_with(".exe")
    {
        params.push_str(&format!(" --exe \"{title}\""));
    }
    let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&params));
    // SAFETY: zero-ended strings that live through the call; no window.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), 0) };
    let started = r > 32;
    if started {
        *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(mb);
    }
    println!("settings       menu: shader heap {mb} MiB {}", if started { "asked as Administrator" } else { "not asked (refused)" });
    started
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The heap's size reaches the log at the start (#2925), and nothing is
    /// said without an NVIDIA driver.
    #[test]
    fn heap_line_says_the_size_and_nothing_without_an_nvidia_driver() {
        assert_eq!(heap_line(None), None);
        assert_eq!(
            heap_line(Some(None)).as_deref(),
            Some("shader heap: 512 MiB, the driver's default")
        );
        assert_eq!(heap_line(Some(Some(2048))).as_deref(), Some("shader heap: 2048 MiB, from the driver profile"));
    }

    #[test]
    fn performance_preset_only_uses_known_picture_settings() {
        for &(key, value) in PERFORMANCE_SETTINGS {
            let setting = darner_game::settings::SETTINGS
                .iter()
                .find(|setting| setting.key == key)
                .unwrap();
            assert_eq!(
                setting.page,
                darner_game::settings::Page::Picture,
                "{key} must remain a tested picture setting"
            );
            assert!(super::super::parse(setting, value).is_some(), "{key} must offer {value}");
        }
    }

    /// Alt+Enter keeps the mode it switched to in the menu's file, the way
    /// the menu's row does: borderless written, windowed (the default) taken
    /// out, and a switch to what is already kept writes nothing.
    #[test]
    fn alt_enter_keeps_the_display_mode_for_the_next_start() {
        if fixed(STARTS.iter().position(|o| o.key == "display_mode").expect("display_mode")) {
            return; // DARNER_DISPLAY_MODE set where the tests run: the option is fixed
        }
        let dir = std::env::temp_dir().join(format!("darner-extra-alt-enter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let mut s = State {
            path: dir.join("settings.ini"),
            file: super::super::file::File::parse(""),
            opts: Vec::new(),
            menu: super::super::menu::Menu::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let kept = |s: &State| menu::value(s, "display_mode");
        alt_enter_switched(&mut s, true);
        let after_on = kept(&s);
        let file_on = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        alt_enter_switched(&mut s, true);
        let after_again = kept(&s);
        alt_enter_switched(&mut s, false);
        let after_off = kept(&s);
        let file_off = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(after_on.as_deref(), Some("borderless"));
        assert!(file_on.contains("display_mode = borderless"), "{file_on:?}");
        assert_eq!(after_again.as_deref(), Some("borderless"));
        assert_eq!(after_off, None);
        assert!(!file_off.contains("display_mode"), "{file_off:?}");
    }


    #[test]
    fn every_start_option_has_a_default_first_and_distinct_values() {
        for o in STARTS {
            let mut seen: Vec<&str> = Vec::new();
            for (v, _) in o.values {
                assert!(!seen.contains(v), "{}: {v} twice", o.key);
                seen.push(v);
            }
        }
    }

    /// Darner's Memory rows: Darner's defaults first, every dimmed one a
    /// row of its own.
    #[test]
    fn darners_memory_rows_start_at_darners_defaults() {
        let first = |key: &str| STARTS[start(key).unwrap_or_else(|| panic!("{key}"))].values[0].0;
        assert_eq!(first("wc_no_back"), "1");
        assert_eq!(first("texture_no_wait"), "1");
        assert_eq!(first("pipeline_release"), "1");
        assert_eq!(first("soft_views"), "1");
        assert_eq!(first("ram_trim"), "driver-cache");
        assert_eq!(first("audio_heap_lock"), "0");
        assert_eq!(first("inplace_view"), "0");
        assert_eq!(first("texture_pass_budget"), "auto");
        for (key, note) in NOT_IN_BUILD {
            assert!(start(key).is_some(), "{key}");
            assert_eq!(not_in_build(key), Some(*note));
        }
        assert_eq!(not_in_build("ram_trim"), None);
    }

    /// The preload's workers row offers auto first and counts the app's
    /// `DARNER_PRELOAD_JOBS` reads as numbers.
    #[test]
    fn the_preload_workers_row_is_auto_then_counts() {
        let i = start("preload_workers").expect("preload_workers");
        assert_eq!(STARTS[i].first, Some("DARNER_PRELOAD_JOBS"));
        assert_eq!(STARTS[i].values[0], ("", "menu.choice.auto"));
        assert!(STARTS[i].values[1..].iter().all(|(v, _)| v.parse::<usize>().is_ok_and(|n| n > 0)));
    }
}
