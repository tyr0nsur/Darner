//! The settings menu's look, as Darner's F1 menu draws it (`darner_gpu::overlay::dmenu`, from
//! Darner's own menu): the tabs along the top, the rows of the tab on the left, what the row
//! picked does and the values it takes on the right. The rows, their values and what
//! changing them does are the menu's (`super::menu`); this file says which tab and section a
//! row is in and hands what the box shows to Darner's painter, which paints a picture the
//! size of the box only when something changes; the overlay blends it over the middle of the
//! game's picture. M switches to the classic panel; if the picture cannot be painted the
//! classic panel is shown instead.

use std::sync::Arc;

use darner_game::settings::{Page, When};

use darner_gpu::overlay::dmenu;

use crate::modules::gameinput::mouse;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RESET, RESET_ALL, RIGHT, UP};

/// Where the cursor is in the new look.
#[derive(Default)]
pub(super) struct Place {
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Asking whether to reset the tab's options to their defaults.
    ask_reset: bool,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
    /// Where the mouse was at the last poll: hover picks a row only when it moved.
    last_cursor: Option<(u32, u32)>,
    /// The tab under the mouse (lit).
    hover_tab: Option<usize>,
    /// The list's first row on a tab, as last painted or as the wheel put it, and whether the
    /// picked row may be off it (the wheel moved the page): `dmenu::MenuView::top`.
    top: Option<(usize, usize, bool)>,
    /// The search box: the words typed while it is open ('/' opens it, Esc closes it), and
    /// the tab it was opened from (the results are a tab of their own, the last).
    search: Option<String>,
    search_from: usize,
    /// When the live card was last read (it is read again every second while F1 shows).
    pub(super) live_at: Option<std::time::Instant>,
    /// A QUICK card taken with Enter / A / Cross: left and right change its value until
    /// Enter or back lets it go (the arrows otherwise move between the cards).
    pub(super) editing: bool,
}

/// The rows changed while the game runs, oldest first: QUICK's CHANGED THIS SESSION.
static RECENT: std::sync::Mutex<Vec<Item>> = std::sync::Mutex::new(Vec::new());
const RECENT_MAX: usize = 6;

/// A row was changed: it joins CHANGED THIS SESSION (where it stays put, so the cursor on
/// it does not jump).
fn note_recent(item: Item) {
    let setting = matches!(
        item,
        Item::Opt(_) | Item::Start(_) | Item::Text | Item::Heap | Item::See | Item::Console | Item::KeyboardDriving | Item::Mnk | Item::Profile
    );
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if setting && !recent.contains(&item) {
        recent.push(item);
        if recent.len() > RECENT_MAX {
            recent.remove(0);
        }
    }
}

/// A row of a tab: an option (an index into the state's) or the menu's style.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Opt(usize),
    Console,
    See,
    /// The size of the new look's text.
    Text,
    /// NVIDIA's shader heap.
    Heap,
    /// One of `super::extra::STARTS`.
    Start(usize),
    /// Writes every F10 setting to a shareable `.ini` (`super::share`).
    Export,
    /// Reads such a file, chosen in a dialog, and applies it.
    Import,
    /// Starts the game again (two presses): at once (`look.restart`), after
    /// preloading the shaders (`look.preload`) or after clearing them
    /// (`look.clear_shaders`); the text keys' prefix.
    Restart(&'static str),
    /// Keyboard driving (takes effect after a restart).
    KeyboardDriving,
    /// Darner's DARNER FOLDER (`false`) and SHADER CACHE FOLDER (`true`) rows
    /// (`super::tools`, `darner_core::folders`).
    Folder(bool),
    /// Darner's Tools actions (`super::tools`): reset all to play defaults,
    /// export and import the game's save, auto-detect run again, zip logs
    /// for a bug report, close, save and close the game, save.
    ResetAll,
    ExportSave,
    ImportSave,
    AutoDetect,
    ZipLogs,
    /// Player profiles (`crate::profiles`): add one, and restart to choose who plays.
    AddPlayer,
    SwitchPlayer,
    Close,
    SaveQuit,
    SaveNow,
    /// Darner's MOUSE AND KEYBOARD: `enabled` in `controls.ini`, at once.
    Mnk,
    /// One of Darner's KEY BINDINGS: a control of `mouse::CONTROLS`; Enter,
    /// then a key or mouse button puts it on it.
    Bind(usize),
    /// The key layout (`mouse::Profile`: classic, modern, custom), at once.
    Profile,
    /// An action: every key, the mouse's sensitivity and its switches back to
    /// their defaults (`mouse::reset_defaults`), on a second press.
    ResetControls,
}

struct Section {
    title: &'static str,
    items: Vec<Item>,
}

struct Tab {
    name: &'static str,
    sections: Vec<Section>,
}

/// The tested options' places: tab, then its sections and their keys. A
/// key that is not an option is passed over; `*style` is the menu's style.
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    // QUICK: the rows players change most, drawn as cards (each still in its own tab), then
    // the rows changed this session (`tabs`).
    (
        QUICK,
        &[("look.section.quick", &["+picture_preset", "resolution", "upscaler_mode", "frame_generation", "+ray_tracing", "+controls"])],
    ),
    // Darner's F1 order: picture, screen effects, lighting, memory, frame
    // generation, display and info, stats panel, controls, tools.
    (
        "look.tab.picture",
        // Darner's Picture rows in Darner's order (`super::picture`): PRESETS (the
        // base's reversible performance preset beside it), RESOLUTION, CONSOLE, ASPECT
        // RATIO, DLSS, FRAME RATE CAP, REFLEX, GPU, DLSS MODEL, SHARPEN AMOUNT,
        // SHARPENER, TEXTURE LOD BIAS; the base's own beside the Darner row
        // nearest them.
        &[
            ("look.section.presets", &["+picture_preset", "+graphics_preset"]),
            (
                "look.section.output",
                &["resolution", "*console", "+aspect_ratio", "+stretch", "upscaler", "upscaler_mode", "scaling_mode", "frame_rate", "reflex", "+adapter"],
            ),
            ("look.section.upscaler", &["+dlss_preset", "upscaler_sharpening", "+sharpener"]),
            ("look.section.detail", &["+mip_bias", "taa", "draw_distance"]),
            ("look.section.world", &["crowd_density", "traffic_density"]),
            ("look.section.ray_tracing", &["+ray_tracing", "+ray_reconstruction", "+rr_preset", "reflection_quality", "+hw_rt_host", "+hw_rt_positions", "+hw_rt_compact"]),
        ],
    ),
    (
        "look.tab.effects",
        &[
            (
                "look.section.effects",
                &["+vignette", "+aim_vignette", "+screen_gradient", "+screen_overlay", "+lens_flare", "+depth_of_field", "+heat_haze", "+weather"],
            ),
            ("look.section.blur", &["motion_blur", "motion_blur_limit", "motion_blur_scale"]),
        ],
    ),
    (
        "look.tab.lighting",
        &[(
            "look.section.image",
            &[
                "+light_estimate",
                "+shadow_lift",
                "exposure",
                "gamma",
                "+neutral_probe",
                "+reflection_estimate",
                "+fog_cap",
                "+water_light",
                "+leave_out",
                "+repainted_textures",
                "+chroma_scrub",
                "+mirror_light",
            ],
        )],
    ),
    // Shadows: the ray-traced ones here, the title's own shadow settings (untested) under them.
    ("look.tab.shadows", &[("look.section.rt_shadows", &["+distant_rt_shadows"])]),
    (
        "look.tab.memory",
        &[
            ("look.section.memory", &["+card_budget", "+stream_budget", "*heap", "+rebar", "nvapi_cvv"]),
            // Darner's Memory rows: its texture quality is the base's texture
            // detail (one row); the rest from `extra::STARTS`.
            ("look.section.copies", &["+wc_no_back", "+inplace_view", "+soft_views", "+texture_no_wait"]),
            ("look.section.texture_memory", &["texture_detail", "+texture_pass_budget"]),
            ("look.section.ram", &["+ram_trim", "+pipeline_release", "+audio_heap_lock"]),
        ],
    ),
    (
        "look.tab.frames",
        &[
            ("look.section.generation", &["frame_generation", "frame_generator", "+fg_backend", "+fsr4_int8", "+movie_gate"]),
            ("look.section.compat", &["+mfg_unlocker", "+force_mfg_rtx40"]),
        ],
    ),
    (
        "look.tab.display",
        &[
            // Darner's order: what is on the screen, then the window, the start and the rest.
            ("look.section.indicators", &["+what_limits_fps", "+fps_line", "+panel_corner", "+advisor"]),
            ("look.section.hud", &["hud_placement", "hud_scale"]),
            ("look.section.language", &["language"]),
            ("look.section.output", &["+display_mode", "+hdr", "sync_interval", "+tearing", "+pace"]),
            ("look.section.start", &["+skip_intro", "+skip_start", "+dark_title"]),
            ("look.section.power", &["+keep_awake", "+pause_idle"]),
            ("look.section.sound", &["+dsp_gain"]),
        ],
    ),
    (
        "look.tab.stats",
        &[
            (
                "look.section.panels",
                &[
                    "+panel_shown",
                    "+perf_overlay",
                    "+stats_see",
                    "+stats_fps",
                    "+stats_game",
                    "+stats_picture",
                    "+stats_gpu",
                    "+stats_memory",
                    "+stats_cpu",
                    "+stats_specs",
                    "+stats_graphs",
                    "+stats_cost",
                    "+panel_scale",
                    "+panel_opacity",
                    "+panel_color",
                ],
            ),
            ("look.section.panel_small", &["+panel_small_detail"]),
        ],
    ),
    (
        "look.tab.controls",
        &[
            // Darner's Controls page: CONTROLS, MOUSE AND KEYBOARD, MOUSE CAPTURE,
            // ENGLISH KEYBOARD; the mouse's rows with DIRECT MOUSE AIM and MAP KEY
            // SPEED; the pads' with OTHER CONTROLLERS and STADIA CONTROLLER; and
            // KEY BINDINGS' list (`fill_bindings`).
            ("look.section.input", &["+controls", "*mnk", "+mouse_capture", "+english_keyboard"]),
            (
                "look.section.mouse",
                &["+sensitivity", "+native_mouse", "+invert_y", "+lmb_melee", "+menu_mouse", "+wheel_invert",
                    "+wheel_sensitivity", "+map_drag_invert", "+map_drag_sensitivity", "+map_key_speed"],
            ),
            ("look.section.camera", &["first_person", "+vehicle_auto_center"]),
            ("look.section.vehicle", &["*keyboard_driving", "+wheel_hold"]),
            ("look.section.binding_options", &["+bindings_only"]),
            (
                "look.section.pad",
                &[
                    "+prompts",
                    "+dualsense",
                    "+ds_triggers",
                    "+ds_trigger_strength",
                    "+ds_lightbar",
                    "+ds_haptics",
                    "+haptics_gain",
                    "+generic_pads",
                    "+hid_pads",
                ],
            ),
            (BINDINGS, &[]),
        ],
    ),
    (
        "look.tab.tools",
        &[
            ("look.section.players", &["*add_player", "*switch_player"]),
            ("look.section.menu", &["*see", "*text", "*export", "*import"]),
            ("look.section.folders", &["*home_folder", "*cache_folder"]),
            ("look.section.shaders", &["*preload", "+preload_workers", "*clear_shaders"]),
            // Darner's ACTIONS, in its order (the base's restart is its SAVE AND RESTART NOW).
            (
                "look.section.actions",
                &["*reset_all", "*export_save", "*import_save", "*auto_detect", "*zip_logs", "*close", "*save_quit", "*restart", "*save_now"],
            ),
        ],
    ),
    // Darner's last tab (`super::advanced`), its rows in Darner's order.
    (
        "look.tab.advanced",
        &[
            ("look.section.ownership", &["+dlc_owned"]),
            (
                "look.section.renderer",
                &[
                    "+early_depth",
                    "+relay",
                    "+card_steps",
                    "+placed_fills",
                    "+narrow_barriers",
                    "+indirect_batch",
                    "+card_buffers_min_kb",
                    "+port_constants",
                    "+thin",
                    "+join_parts",
                    "+async_submit",
                    "+recording_threads",
                    "+bake_flush_narrow",
                ],
            ),
            ("look.section.title_fixes", &["+rain_range", "+record_guard", "+skip_title_asserts"]),
        ],
    ),
];

/// The section of KEY BINDINGS (Darner's): a row per control of
/// `mouse::CONTROLS`, filled in by [`fill_bindings`].
const BINDINGS: &str = "look.section.bindings";

/// The rows of KEY BINDINGS' section: the key layout (the classic F10
/// Controls tab's profile), every control the keys and mouse buttons can be
/// put on, then the action that resets them all (its Reset defaults).
fn fill_bindings(tabs: &mut [Tab], profile: mouse::Profile) {
    for section in tabs.iter_mut().flat_map(|t| t.sections.iter_mut()).filter(|s| s.title == BINDINGS) {
        section.items = std::iter::once(Item::Profile)
            .chain(mouse::CONTROLS.iter().enumerate()
                .filter(|(_, meta)| mouse::supports_binding(profile, meta.key))
                .map(|(i, _)| Item::Bind(i)))
            .chain(std::iter::once(Item::ResetControls))
            .collect();
    }
}

/// The key layouts' names, in `mouse::Profile::ALL`'s order.
fn profile_name(p: mouse::Profile) -> &'static str {
    t(match p {
        mouse::Profile::Darner => "look.profile.darner",
        mouse::Profile::Classic => "look.profile.classic",
        mouse::Profile::Modern => "look.profile.modern",
        mouse::Profile::Custom => "look.profile.custom",
    })
}

fn profile_index() -> usize {
    mouse::Profile::ALL.iter().position(|&p| p == mouse::profile()).unwrap_or(0)
}

/// The key layout set (live, kept in `controls.ini`), as the classic tab does.
fn set_profile(s: &mut State, to: usize) {
    let p = mouse::Profile::ALL[to.min(mouse::Profile::ALL.len() - 1)];
    if p == mouse::profile() {
        return;
    }
    match mouse::set_profile(p) {
        Ok(path) => println!("settings       menu: key layout -> {} ({})", p.as_str(), path.display()),
        Err(e) => s.menu.note = Some(darner_core::i18n::format("look.mnk.not_saved", &[&e])),
    }
}

/// Whether MOUSE AND KEYBOARD is fixed by what goes first: `DARNER_CONTROLS`
/// (pad or mnk) or `DARNER_MNK`.
fn mnk_fixed() -> Option<&'static str> {
    if mouse::controls_mode() != mouse::ControlsMode::Auto {
        Some("DARNER_CONTROLS")
    } else if std::env::var_os("DARNER_MNK").is_some_and(|v| !v.is_empty()) {
        Some("DARNER_MNK")
    } else {
        None
    }
}

/// A control's keys as KEY BINDINGS shows them: none in the language shown.
fn binding_shown(control: usize) -> String {
    let shown = mouse::format_binding(mouse::CONTROLS[control].key);
    if shown == "(unbound)" { t("look.bind.none").to_owned() } else { shown }
}

/// The untested options' tabs, by their keys.
const UNTESTED_TABS: [&str; 4] = ["look.tab.quality", "look.tab.shadows", "look.tab.textures", "look.tab.water"];

/// The Darner tab each group of untested options sits in (as [`UNTESTED_TABS`]): the
/// title's quality settings under Picture, its shadows and water under Lighting, its
/// textures under Memory (where Darner keeps texture quality), each a section of its own
/// named by the group.
const UNTESTED_INTO: [&str; 4] = ["look.tab.picture", "look.tab.shadows", "look.tab.memory", "look.tab.lighting"];

/// The QUICK tab, first: its first section's rows drawn as cards.
const QUICK: &str = "look.tab.quick";
/// The search's results: a tab after the others, shown while the box is open.
const SEARCH: &str = "look.tab.search";
/// The results' section (its heading says how many match).
const RESULTS: &str = "look.section.results";

fn untested_tab(key: &str) -> usize {
    if key.contains("shadow") || key.starts_with("rt_") {
        1
    } else if key.starts_with("water") || key.starts_with("volumetrics") {
        3
    } else if key.starts_with("tex_")
        || key.contains("lod")
        || key.contains("texture")
        || key.contains("mip")
        || key.contains("cull")
        || key.contains("decoration")
        || key == "object_detail_distance"
    {
        2
    } else {
        0
    }
}

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key);
    let mut placed = vec![false; s.opts.len()];
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section {
                    title,
                    items: keys
                        .iter()
                        .filter_map(|&k| {
                            if k == "*see" {
                                return Some(Item::See);
                            }
                            if k == "*text" {
                                return Some(Item::Text);
                            }
                            if k == "*heap" {
                                return Some(Item::Heap);
                            }
                            if k == "*restart" {
                                return Some(Item::Restart("look.save_restart"));
                            }
                            if let Some(item) = tools_item(k) {
                                return Some(item);
                            }
                            if k == "*preload" {
                                return Some(Item::Restart("look.preload"));
                            }
                            if k == "*clear_shaders" {
                                return Some(Item::Restart("look.clear_shaders"));
                            }
                            if k == "*export" {
                                return Some(Item::Export);
                            }
                            if k == "*import" {
                                return Some(Item::Import);
                            }
                            if k == "*keyboard_driving" {
                                return Some(Item::KeyboardDriving);
                            }
                            if k == "*mnk" {
                                return Some(Item::Mnk);
                            }
                            if let Some(key) = k.strip_prefix('+') {
                                return super::extra::start(key).map(Item::Start);
                            }
                            if k == "*console" {
                                return Some(Item::Console);
                            }
                            // Tested options, and an untested one a section names (it then
                            // leaves the untested group).
                            let o = find(k).filter(|&o| matches!(s.opts[o].def.page, Page::Picture | Page::Untested))?;
                            placed[o] = true;
                            Some(Item::Opt(o))
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    fill_bindings(&mut tabs, mouse::profile());
    // Tested options this layout does not name: under "Other" in the first tab.
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !placed[o] && s.opts[o].def.page == Page::Picture)
        .map(Item::Opt)
        .collect();
    if let Some(picture) = tabs.iter_mut().find(|t| t.name == "look.tab.picture") {
        picture.sections.push(Section { title: "look.section.other", items: other });
    }
    let mut untested: Vec<Vec<Item>> = vec![Vec::new(); UNTESTED_TABS.len()];
    for (o, opt) in s.opts.iter().enumerate() {
        if opt.def.page == Page::Untested && !placed[o] {
            untested[untested_tab(opt.def.key)].push(Item::Opt(o));
        }
    }
    for ((title, into), items) in UNTESTED_TABS.iter().zip(UNTESTED_INTO).zip(untested) {
        match tabs.iter_mut().find(|t| t.name == into) {
            Some(tab) => tab.sections.push(Section { title, items }),
            None => tabs.push(Tab { name: title, sections: vec![Section { title, items }] }),
        }
    }
    // What the menu does (restart, preload, export...): buttons under the list on every tab,
    // as Darner shows its actions, and in no section of their own.
    let mut actions = Vec::new();
    for t in &mut tabs {
        for section in &mut t.sections {
            actions.extend(section.items.iter().copied().filter(is_action));
            section.items.retain(|i| !is_action(i));
        }
        t.sections.retain(|s| !s.items.is_empty());
    }
    tabs.retain(|t| !t.sections.is_empty());
    // Every button on QUICK and Tools; on the other tabs only the three that save (so the
    // foot is one line there, not three).
    if !actions.is_empty() {
        for t in &mut tabs {
            let items: Vec<Item> = if t.name == QUICK || t.name == "look.tab.tools" {
                actions.clone()
            } else {
                actions.iter().copied().filter(is_save_button).collect()
            };
            if !items.is_empty() {
                t.sections.push(Section { title: ACTIONS, items });
            }
        }
    }
    // QUICK's second part: the rows changed this session that are not cards already.
    if let Some(quick) = tabs.iter_mut().find(|t| t.name == QUICK) {
        let cards: Vec<Item> = quick.sections.first().map(|s| s.items.clone()).unwrap_or_default();
        let recent: Vec<Item> = RECENT.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().filter(|i| !cards.contains(i)).collect();
        if !recent.is_empty() {
            quick.sections.insert(1, Section { title: "look.section.recent", items: recent });
        }
    }
    // The search's results: every row whose name has all the words typed, once, in the
    // order of the tabs (not QUICK's copies, nor the buttons).
    if let Some(words) = &s.menu.look.search {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let mut found: Vec<Item> = Vec::new();
        for t in tabs.iter().filter(|t| t.name != QUICK) {
            for section in t.sections.iter().filter(|s| s.title != ACTIONS) {
                for &item in &section.items {
                    let name = format!("{} {}", label_of(s, item), t_section(section.title)).to_lowercase();
                    if !words.is_empty() && words.iter().all(|w| name.contains(w.as_str())) && !found.contains(&item) {
                        found.push(item);
                    }
                }
            }
        }
        tabs.push(Tab { name: SEARCH, sections: vec![Section { title: RESULTS, items: found }] });
    }
    tabs
}

/// A section's heading in the language shown (the untested groups are named by tab keys).
fn t_section(title: &'static str) -> &'static str {
    t(title)
}

/// A row's name as the list shows it (for the search).
fn label_of(s: &State, item: Item) -> String {
    match item {
        Item::Opt(o) => menu::setting_label(s.opts[o].def).to_owned(),
        Item::Start(i) => t(&format!("look.start.{}.label", super::extra::STARTS[i].key)).to_owned(),
        Item::Bind(i) => t(&format!("look.bind.{}", mouse::CONTROLS[i].key)).to_owned(),
        Item::Text => t("look.text.label").to_owned(),
        Item::Heap => t("look.heap.label").to_owned(),
        Item::See => t("look.see.label").to_owned(),
        Item::Console => t("look.console.label").to_owned(),
        Item::KeyboardDriving => t("controls.keyboard_driving.label").to_owned(),
        Item::Mnk => t("look.mnk.label").to_owned(),
        Item::Profile => t("look.profile.label").to_owned(),
        Item::ResetControls => t("look.reset_controls.label").to_owned(),
        Item::Folder(cache) => t(if cache { "look.cache_folder.label" } else { "look.home_folder.label" }).to_owned(),
        Item::Export => t("look.share.export.label").to_owned(),
        Item::Import => t("look.share.import.label").to_owned(),
        Item::Restart(key) => t(&format!("{key}.label")).to_owned(),
        item => tools_action(item).map(|key| t(&format!("{key}.label")).to_owned()).unwrap_or_default(),
    }
}

/// Whether the search box is open (its letters are not the menu's keys then).
pub(super) fn searching(s: &State) -> bool {
    s.menu.look.search.is_some()
}

/// The keys pressed this poll (down now, not at the last), for the search box: '/' opens
/// it; while open, letters, digits and spaces type, Backspace takes one back and Esc
/// closes it. Whether the menu is to be painted again.
pub(super) fn search_input(s: &mut State, pressed: &[u8]) -> bool {
    if s.menu.look.choosing.is_some() || s.menu.look.ask_reset || super::tools::list_open() {
        return false;
    }
    let Some(mut words) = s.menu.look.search.clone() else {
        if pressed.iter().any(|&vk| vk == 0xBF || vk == 0x6F) {
            s.menu.look.search_from = s.menu.look.tab;
            s.menu.look.search = Some(String::new());
            s.menu.look.tab = tabs(s).len() - 1;
            s.menu.look.row.resize(s.menu.look.tab + 1, 0);
            s.menu.look.row[s.menu.look.tab] = 0;
            s.menu.look.top = None;
            return true;
        }
        return false;
    };
    // A tab clicked while searching: the search is left for it.
    let results = tabs(s).len() - 1;
    if s.menu.look.tab != results {
        s.menu.look.search = None;
        return true;
    }
    let mut changed = false;
    for &vk in pressed {
        let typed = match vk {
            0x1B => {
                s.menu.look.search = None;
                s.menu.look.tab = s.menu.look.search_from;
                s.menu.look.top = None;
                return true;
            }
            0x08 => {
                changed |= words.pop().is_some();
                continue;
            }
            0x30..=0x39 | 0x41..=0x5A => (vk as char).to_ascii_lowercase(),
            0x60..=0x69 => (b'0' + (vk - 0x60)) as char,
            0x20 => ' ',
            0xBD | 0x6D => '-',
            _ => continue,
        };
        if words.chars().count() < 32 {
            words.push(typed);
            changed = true;
        }
    }
    if changed {
        s.menu.look.search = Some(words);
        let results = tabs(s).len() - 1;
        s.menu.look.tab = results;
        s.menu.look.row.resize(results + 1, 0);
        s.menu.look.row[results] = 0;
        s.menu.look.top = None;
    }
    changed
}

/// The section of the actions (drawn as buttons, with no heading).
const ACTIONS: &str = "look.section.actions";

/// The note of a `STARTS` row this build cannot act on yet (Darner's feature not in it):
/// shown dimmed, with the note in place of its help; none for a row that works.
/// Lighting rows that do nothing with the ray tracing the menu shows are dimmed too, live:
/// they open as soon as the Ray tracing row is set OFF.
fn waiting(s: &State, i: usize) -> Option<&'static str> {
    if super::advanced::waiting(i) {
        return Some("look.start.waiting");
    }
    let key = super::extra::STARTS[i].key;
    super::extra::not_in_build(key)
        .or_else(|| super::lighting::locked_note(key))
        .or_else(|| super::lighting::rays_note(s, key))
}

/// Whether a row is something the menu does rather than a setting: shown as a button.
fn is_action(item: &Item) -> bool {
    matches!(
        item,
        Item::Restart(_)
            | Item::Export
            | Item::Import
            | Item::ResetAll
            | Item::ExportSave
            | Item::ImportSave
            | Item::AutoDetect
            | Item::ZipLogs
            | Item::AddPlayer
            | Item::SwitchPlayer
            | Item::Close
            | Item::SaveQuit
            | Item::SaveNow
    )

}

/// The buttons that save, shown on every tab (the others are on QUICK and Tools only).
fn is_save_button(item: &Item) -> bool {
    matches!(item, Item::SaveQuit | Item::SaveNow | Item::Restart("look.save_restart"))
}

/// Darner's Tools rows by their `LAYOUT` keys.
fn tools_item(key: &str) -> Option<Item> {
    Some(match key {
        "*home_folder" => Item::Folder(false),
        "*cache_folder" => Item::Folder(true),
        "*reset_all" => Item::ResetAll,
        "*export_save" => Item::ExportSave,
        "*import_save" => Item::ImportSave,
        "*auto_detect" => Item::AutoDetect,
        "*zip_logs" => Item::ZipLogs,
        "*add_player" => Item::AddPlayer,
        "*switch_player" => Item::SwitchPlayer,
        "*close" => Item::Close,
        "*save_quit" => Item::SaveQuit,
        "*save_now" => Item::SaveNow,
        _ => return None,
    })
}

/// The label, value and help key prefix of a Darner Tools action.
fn tools_action(item: Item) -> Option<&'static str> {
    Some(match item {
        Item::ResetAll => "look.reset_all",
        Item::ExportSave => "look.export_save",
        Item::ImportSave => "look.import_save",
        Item::AutoDetect => "look.auto",
        Item::ZipLogs => "look.zip_logs",
        Item::AddPlayer => "look.add_player",
        Item::SwitchPlayer => "look.switch_player",
        Item::Close => "look.close",
        Item::SaveQuit => "look.save_quit",
        Item::SaveNow => "look.save_now",
        _ => return None,
    })
}

fn rows(tab: &Tab) -> Vec<Item> {
    tab.sections.iter().flat_map(|s| s.items.iter().copied()).collect()
}

fn t(key: &str) -> &str {
    darner_core::i18n::text(key)
}

/// How many values a row has and the index of the one it has, in the order
/// the help lists them; none for a row whose value is not chosen here.
fn values_of(s: &State, item: &Item) -> Option<(usize, usize)> {
    match *item {
        Item::Opt(o) if s.opts[o].env.is_none() => Some((s.opts[o].def.choices.len() + 1, menu::index(s.opts[o].wanted))),
        Item::Text => Some((TEXTS.len(), TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0))),
        Item::Heap => {
            let now = super::extra::asked().or(super::extra::heap().flatten());
            Some((super::extra::HEAPS.len(), super::extra::HEAPS.iter().position(|&mb| Some(mb) == now).unwrap_or(0)))
        }
        // (PRESETS is stepped and applied by its own keys.)
        Item::Start(i) if super::picture::is_preset(i) => None,
        Item::Start(i) if !super::extra::fixed(i) && waiting(s, i).is_none() => Some((super::extra::STARTS[i].values.len(), super::picture::current(s, i))),
        Item::See => Some((menu::SEES.len(), menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(0))),
        Item::Console if !menu::console_fixed() => Some((2, usize::from(menu::series_s(s)))),
        Item::KeyboardDriving => Some((2, usize::from(mouse::keyboard_driving_wanted()))),
        Item::Folder(cache) if !super::tools::folder_fixed(cache) => {
            let choices = super::tools::folder_choices(cache);
            Some((choices.len(), super::tools::folder_at(cache, &choices)))
        }
        Item::Mnk if mnk_fixed().is_none() => Some((2, usize::from(mouse::live_enabled()))),
        Item::Profile => Some((mouse::Profile::ALL.len(), profile_index())),
        _ => None,
    }
}

/// The row given its value `to`, an index as [`values_of`] counts.
fn set_to(s: &mut State, item: Item, to: usize) {
    match item {
        Item::Opt(o) => {
            if menu::index(s.opts[o].wanted) != to {
                menu::change(s, o, menu::pick(to));
            }
        }
        Item::Text => menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0)),
        Item::Heap => {
            let mb = super::extra::HEAPS[to];
            let now = super::extra::asked().or(super::extra::heap().flatten());
            if Some(mb) != now && !super::extra::set_heap(mb) {
                s.menu.note = Some(t("look.heap.refused").to_owned());
            }
        }
        Item::Start(i) => {
            if super::extra::current(s, i) != to {
                super::extra::set(s, i, to);
                let o = &super::extra::STARTS[i];
                super::picture::after_set(o.key, o.values[to].0);
            }
        }
        Item::See => menu::set_see(s, menu::SEES[to]),
        Item::Console => {
            if (to == 1) != menu::series_s(s) {
                menu::switch_console(s);
            }
        }
        Item::KeyboardDriving => menu::set_keyboard_driving(s, to != 0),
        Item::Folder(cache) => {
            let choices = super::tools::folder_choices(cache);
            if let Some((value, _)) = choices.get(to) {
                super::tools::set_folder(s, cache, value);
            }
        }
        Item::Mnk => set_mnk(s, to != 0),
        Item::Profile => set_profile(s, to),
        Item::Restart(_)
        | Item::Export
        | Item::Import
        | Item::ResetAll
        | Item::ExportSave
        | Item::ImportSave
        | Item::AutoDetect
        | Item::ZipLogs
        | Item::AddPlayer
        | Item::SwitchPlayer
        | Item::Close
        | Item::SaveQuit
        | Item::SaveNow
        | Item::Bind(_)
        | Item::ResetControls => {}
    }
}

/// MOUSE AND KEYBOARD set (live, kept in `controls.ini`).
fn set_mnk(s: &mut State, on: bool) {
    if on == mouse::live_enabled() {
        return;
    }
    match mouse::set_live_enabled(on) {
        Ok(path) => println!("settings       menu: mouse and keyboard -> {} ({})", if on { "on" } else { "off" }, path.display()),
        Err(e) => s.menu.note = Some(darner_core::i18n::format("look.mnk.not_saved", &[&e])),
    }
}

/// The mouse on the menu, as Darner's menu takes it: a click on a tab turns to it, on Q or E
/// turns back or on, on a row picks it and steps its value (back on its `<`), on a button
/// does what it does (twice for a restart), on an answer answers; the wheel moves the cursor.
/// True if anything changed.
pub(super) fn mouse(s: &mut State) -> bool {
    // Clicks come from their window messages, each where it landed: the button's state, read
    // once a frame, misses a quick click at the menu's frame rate (it needed a slow "focused"
    // click).
    let clicks = mouse::take_menu_clicks();
    let notches = mouse::take_menu_wheel();
    if menu::rebinding(s).is_some() { return false; }
    let mut changed = false;
    if notches != 0 {
        if s.menu.look.choosing.is_some() || s.menu.look.ask_reset {
            // A value list or the question: the wheel steps through it.
            let act = if notches > 0 { UP } else { DOWN };
            for _ in 0..notches.unsigned_abs().min(8) {
                act_on(s, act);
            }
        } else {
            // The wheel scrolls the page, three rows a notch; the selection stays.
            let (tab, top, total, shown) = settle_top(s);
            let most = total.saturating_sub(shown) as i64;
            let to = (top as i64 - i64::from(notches) * 3).clamp(0, most) as usize;
            s.menu.look.top = Some((tab, to, true));
        }
        changed = true;
    }
    let point = cursor_on_output();
    if hover(s, point) {
        changed = true;
    }
    for (at, size) in clicks {
        let hit = dmenu::painted_output().and_then(|output| client_to_output(at, size, output)).and_then(dmenu::hit_at);
        if let Some(hit) = hit {
            click(s, hit);
            changed = true;
        }
    }
    settle_top(s);
    changed
}

/// The place among the tab's rows of line `row` of the painted list: the lines before it that
/// are rows.
/// The painted line of the tab's row `item` (the inverse of [`row_item`]).
fn line_of(s: &State, item: usize) -> Option<usize> {
    let v = view(s);
    let mut seen = 0;
    for (n, line) in v.lines.iter().enumerate() {
        if matches!(line, Line::Heading(_)) {
            continue;
        }
        if seen == item {
            return Some(n);
        }
        seen += 1;
    }
    None
}

fn row_item(s: &State, row: usize) -> usize {
    let v = view(s);
    v.lines[..row.min(v.lines.len())].iter().filter(|l| !matches!(l, Line::Heading(_))).count()
}

/// The mouse moved to `point` (none: off the box): the row under it is picked, its value left
/// as it is, and the tab under it lit, as Darner's menu does on hover. True if anything changed.
fn hover(s: &mut State, point: Option<(u32, u32)>) -> bool {
    let hit = point.and_then(dmenu::hit_at);
    let tab = match hit {
        Some(dmenu::Hit::Tab(tab)) => Some(tab),
        _ => None,
    };
    let mut changed = s.menu.look.hover_tab != tab;
    s.menu.look.hover_tab = tab;
    if point == s.menu.look.last_cursor {
        return changed;
    }
    s.menu.look.last_cursor = point;
    if let Some(dmenu::Hit::Row { row, .. }) = hit
        && s.menu.look.choosing.is_none()
        && !s.menu.look.ask_reset
    {
        let item = row_item(s, row);
        let tab = s.menu.look.tab;
        if s.menu.look.row.len() <= tab {
            s.menu.look.row.resize(tab + 1, 0);
        }
        if s.menu.look.row[tab] != item {
            s.menu.look.row[tab] = item;
            // A restart's "press again" stands only on the row that said it.
            s.menu.note = None;
            changed = true;
        }
    }
    changed
}

/// Works out the list's first row for the picked row and keeps it (one rule, `dmenu::list_top`,
/// the painter's own: the list stays while the picked row is on it or a button is picked, and
/// the wheel's page stays until a key moves the selection). Returns the tab, the first row,
/// the rows in all and the rows shown.
pub(super) fn settle_top(s: &mut State) -> (usize, usize, usize, usize) {
    let v = view(s);
    let tab = v.tab;
    let listed: Vec<usize> = (0..v.lines.len()).filter(|&i| !matches!(v.lines[i], Line::Action(_))).collect();
    let has_buttons = listed.len() < v.lines.len();
    let shown = dmenu::rows_shown(has_buttons);
    let total = listed.len();
    let at = listed.iter().position(|&i| i == v.picked);
    let kept = s.menu.look.top.filter(|&(t, ..)| t == tab).map(|(_, top, free)| (top, free));
    let top = dmenu::list_top(kept, at, total, shown);
    s.menu.look.top = Some((tab, top, kept.is_some_and(|(_, free)| free)));
    (tab, top, total, shown)
}

/// What a click on `hit` does.
fn click(s: &mut State, hit: dmenu::Hit) {
    match hit {
        dmenu::Hit::Answer(yes) => act_on(s, if yes { CONFIRM } else { BACK }),
        dmenu::Hit::Tab(tab) => {
            s.menu.look.tab = tab;
            s.menu.look.choosing = None;
            s.menu.note = None;
        }
        dmenu::Hit::Row { row, back } => {
            let item = row_item(s, row);
            let tab = s.menu.look.tab;
            let action = tabs(s).get(tab).map(rows).and_then(|r| r.get(item).copied()).is_some_and(|i| is_action(&i));
            if s.menu.look.row.len() <= tab {
                s.menu.look.row.resize(tab + 1, 0);
            }
            // A restart's "press again" stands only on the row that said it.
            if s.menu.look.row[tab] != item {
                s.menu.note = None;
            }
            s.menu.look.row[tab] = item;
            s.menu.look.choosing = None;
            act_on(s, if action { CONFIRM } else if back { LEFT } else { RIGHT });
        }
    }
}

/// Whether the left mouse button is down with one of our windows in front.
pub(super) fn rebind_mouse_down() -> bool {
    left_button_down()
}

fn left_button_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // SAFETY: a plain key-state query.
    our_window().is_some() && unsafe { GetAsyncKeyState(0x01) } < 0
}

/// One of our windows in front, if one is.
fn our_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain window queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, &mut process);
        (process == std::process::id()).then_some(hwnd)
    }
}

/// The mouse's place in pixels of the output the menu was painted for, scaled from the
/// window's client area (as Darner's `client_to_backbuffer`); none outside it.
fn cursor_on_output() -> Option<(u32, u32)> {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos};
    let hwnd = our_window()?;
    let output = dmenu::painted_output()?;
    let mut pt = POINT { x: 0, y: 0 };
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: plain cursor and window queries into locals.
    let ok = unsafe { GetCursorPos(&mut pt) != 0 && ScreenToClient(hwnd, &mut pt) != 0 && GetClientRect(hwnd, &mut rect) != 0 };
    ok.then_some(())?;
    client_to_output((pt.x, pt.y), (rect.right - rect.left, rect.bottom - rect.top), output)
}

/// `(cx, cy)` in a client area of `client` scaled to an output of `(width, height)`.
fn client_to_output((cx, cy): (i32, i32), (cw, ch): (i32, i32), (width, height): (u32, u32)) -> Option<(u32, u32)> {
    if cw <= 0 || ch <= 0 || width == 0 || height == 0 || cx < 0 || cy < 0 || cx >= cw || cy >= ch {
        return None;
    }
    let x = (cx as u64 * u64::from(width) / cw as u64) as u32;
    let y = (cy as u64 * u64::from(height) / ch as u64) as u32;
    Some((x.min(width - 1), y.min(height - 1)))
}

/// The new look's share of a press: `act`, the actions pressed or repeating.
pub(super) fn act_on(s: &mut State, act: u32) {
    // A key (or a click) moves the selection: the list follows it again.
    if let Some((.., free)) = s.menu.look.top.as_mut() {
        *free = false;
    }
    let tabs = tabs(s);
    let n = tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = s.menu.look.tab.min(n - 1);
    let tab = s.menu.look.tab;
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row[tab].min(list.len().saturating_sub(1));
    // A restart row pressed once: its "press again" note stands.
    let armed = match list.get(at) {
        Some(Item::Restart(key)) => s.menu.note.as_deref() == Some(t(&format!("{key}.again"))),
        Some(Item::ResetControls) => s.menu.note.as_deref() == Some(t("look.reset_controls.again")),
        _ => false,
    };
    s.menu.note = super::tools::take_zip_note().map(str::to_owned);
    // IMPORT SAVE's or AUTO-DETECT's list, in place of the rows.
    if super::tools::list_open() {
        super::tools::list_act(s, act);
        return;
    }
    // Reset the tab? Yes or no, nothing else.
    if s.menu.look.ask_reset {
        if act & CONFIRM != 0 {
            for item in &list {
                if let Item::Opt(o) = *item
                    && s.opts[o].env.is_none()
                {
                    menu::change(s, o, None);
                }
            }
            s.menu.look.ask_reset = false;
        } else if act & BACK != 0 {
            s.menu.look.ask_reset = false;
        }
        return;
    }
    // Choosing from the row's list: up and down move, Enter takes, back leaves.
    if let Some(k) = s.menu.look.choosing {
        let Some((n, _)) = list.get(at).and_then(|i| values_of(s, i)) else {
            s.menu.look.choosing = None;
            return;
        };
        if act & UP != 0 {
            s.menu.look.choosing = Some((k + n - 1) % n);
        } else if act & DOWN != 0 {
            s.menu.look.choosing = Some((k + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            note_recent(list[at]);
            set_to(s, list[at], k);
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    // QUICK's cards are three a line: the arrows move between them, and Enter (A, Cross)
    // takes one, whose value left and right then change until Enter or back lets it go.
    let cards = if tabs[tab].name == QUICK && s.menu.look.search.is_none() {
        tabs[tab].sections.first().map_or(0, |c| c.items.len())
    } else {
        0
    };
    if at >= cards || act & (PREV_PAGE | NEXT_PAGE) != 0 {
        s.menu.look.editing = false;
    }
    if at < cards {
        if let Some(to) = card_move(s.menu.look.editing, act, at, cards, list.len()) {
            s.menu.look.row[tab] = to;
            return;
        }
        if s.menu.look.editing {
            if act & (CONFIRM | BACK) != 0 {
                s.menu.look.editing = false;
                return;
            }
        } else if act & CONFIRM != 0 && list.get(at).is_some_and(|i| values_of(s, i).is_some() || matches!(i, Item::Start(_))) {
            s.menu.look.editing = true;
            return;
        }
    }
    // The buttons under the list sit in lines: up and down go to the nearest one on the line
    // above or below (from the top line up to the list, from the bottom line round to the top).
    if act & (UP | DOWN) != 0 && list.get(at).is_some_and(is_action) {
        let down = act & DOWN != 0;
        let stepped = line_of(s, at).and_then(|line| dmenu::button_line_step(line, down)).map(|line| row_item(s, line));
        s.menu.look.row[tab] = match stepped {
            Some(to) => to,
            None if down => 0,
            None => list.iter().position(is_action).map_or(at, |first| (first + list.len() - 1) % list.len()),
        };
        return;
    }
    // The buttons under the list sit side by side: left and right go along them.
    if act & (LEFT | RIGHT) != 0 && list.get(at).is_some_and(is_action) {
        let to = if act & LEFT != 0 { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(to) = to.filter(|&to| list.get(to).is_some_and(is_action)) {
            s.menu.look.row[tab] = to;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.look.row[tab] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.look.row[tab] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.look.tab = (tab + n - 1) % n;
    } else if act & NEXT_PAGE != 0 {
        s.menu.look.tab = (tab + 1) % n;
    } else if act & RESET_ALL != 0 {
        s.menu.look.ask_reset = true;
    } else if act & CONFIRM != 0
        && let Some((n, now)) = list.get(at).and_then(|i| values_of(s, i))
        && n > 2
    {
        s.menu.look.choosing = Some(now);
    } else if act & (LEFT | RIGHT | CONFIRM | RESET) != 0 {
        let back = act & LEFT != 0;
        if let Some(&item) = list.get(at) {
            note_recent(item);
        }
        match list.get(at) {
            Some(Item::Export) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::export(s));
                }
            }
            Some(Item::Import) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::start_import(s));
                }
            }
            Some(&Item::Restart(key)) => {
                if act & CONFIRM != 0 {
                    if !armed {
                        s.menu.note = Some(t(&format!("{key}.again")).to_owned());
                    } else {
                        let done = match key {
                            "look.preload" => super::extra::restart_to_preload(),
                            "look.clear_shaders" => super::extra::restart_to_clear_shaders(),
                            "look.save_restart" => {
                                super::tools::save_now(s);
                                super::extra::restart()
                            }
                            _ => super::extra::restart(),
                        };
                        if !done {
                            s.menu.note = Some(t(&format!("{key}.failed")).to_owned());
                        }
                    }
                }
            }
            Some(&Item::Folder(cache)) => {
                if super::tools::folder_fixed(cache) {
                    s.menu.note = Some(darner_core::i18n::format(
                        "look.folder.fixed",
                        &[&if cache { "DARNER_CACHE_DIR" } else { "DARNER_HOME" }],
                    ));
                } else {
                    let choices = super::tools::folder_choices(cache);
                    let (n, now) = (choices.len(), super::tools::folder_at(cache, &choices));
                    let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                    super::tools::set_folder(s, cache, &choices[to].0);
                }
            }
            Some(&item @ (Item::ResetAll | Item::ExportSave | Item::ImportSave | Item::AutoDetect | Item::ZipLogs | Item::AddPlayer | Item::SwitchPlayer | Item::Close | Item::SaveQuit | Item::SaveNow)) => {
                if act & CONFIRM != 0 {
                    match item {
                        Item::ResetAll => super::tools::reset_all(s),
                        Item::ExportSave => super::tools::export_save(s),
                        Item::ImportSave => super::tools::open_import(s),
                        Item::AutoDetect => super::tools::run_auto(s),
                        Item::ZipLogs => super::tools::zip_logs(s),
                        Item::AddPlayer => super::tools::add_player(s),
                        Item::SwitchPlayer => super::tools::switch_player(s),
                        Item::Close => menu::close(s),
                        Item::SaveQuit => super::tools::save_and_quit(s),
                        _ => super::tools::save_now(s),
                    }
                }
            }
            Some(Item::Text) => {
                let now = TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0);
                let n = TEXTS.len();
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                menu::set_value(s, "text", (to != 0).then_some(TEXTS[to].0));
            }
            Some(Item::Heap) => {
                if act & RESET == 0 {
                    let now = super::extra::asked().or(super::extra::heap().flatten());
                    let to = match now {
                        Some(1024) if !back => 2048,
                        Some(2048) if back => 1024,
                        Some(mb @ (1024 | 2048)) => mb,
                        _ => if back { 2048 } else { 1024 },
                    };
                    if Some(to) != now && !super::extra::set_heap(to) {
                        s.menu.note = Some(t("look.heap.refused").to_owned());
                    }
                }
            }
            Some(&Item::Start(i)) if super::extra::STARTS[i].key == "graphics_preset" => {
                if act & CONFIRM != 0 {
                    super::extra::toggle_performance_preset(s);
                } else if act & RIGHT != 0 {
                    super::extra::apply_performance_preset(s);
                } else if act & (RESET | LEFT) != 0 {
                    super::extra::restore_performance_preset(s);
                }
            }
            Some(&Item::Start(i)) if super::picture::is_preset(i) => {
                if act & RESET != 0 {
                    super::picture::reset_preset(s);
                } else if act & CONFIRM != 0 {
                    let at = super::picture::current(s, i);
                    super::picture::apply_preset(s, i, at);
                } else {
                    super::picture::step_preset(s, i, back);
                }
            }
            Some(&Item::Start(i)) if super::extra::fixed(i) => {
                s.menu.note = Some(t("look.start.fixed").to_owned());
            }
            // Darner's rows this build has no feature for yet: shown, not changed.
            Some(&Item::Start(i)) if waiting(s, i).is_some() => {
                s.menu.note = waiting(s, i).map(|n| t(n).to_owned());
            }
            Some(&Item::Start(i)) => {
                let n = super::extra::STARTS[i].values.len();
                let now = super::extra::current(s, i);
                let default = if super::extra::STARTS[i].key == "vehicle_auto_center"
                    && mouse::profile() == mouse::Profile::Darner { 2 } else { 0 };
                let to = if act & RESET != 0 { default } else if back { (now + n - 1) % n } else { (now + 1) % n };
                super::extra::set(s, i, to);
                let o = &super::extra::STARTS[i];
                super::picture::after_set(o.key, o.values[to].0);
            }
            Some(Item::See) => {
                let now = menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(2);
                let count = menu::SEES.len();
                let to = if act & RESET != 0 {
                    menu::SEE_DEFAULT
                } else {
                    menu::SEES[if back { (now + count - 1) % count } else { (now + 1) % count }]
                };
                menu::set_see(s, to);
            }
            Some(Item::Console) if menu::console_fixed() => {
                s.menu.note = Some(t("look.console.cli").to_owned());
            }
            Some(Item::Console) => {
                if act & RESET == 0 || menu::series_s(s) {
                    menu::switch_console(s);
                }
            }
            Some(Item::KeyboardDriving) => {
                let now = usize::from(mouse::keyboard_driving_wanted());
                let to = if act & RESET != 0 { 0 } else { 1 - now };
                if to != now {
                    menu::set_keyboard_driving(s, to != 0);
                }
            }
            Some(Item::Mnk) => match mnk_fixed() {
                Some(var) => s.menu.note = Some(darner_core::i18n::format("look.start.fixed_by", &[&var])),
                // Off by default: the mouse is not captured unless it is on.
                None => set_mnk(s, act & RESET == 0 && !mouse::live_enabled()),
            },
            Some(Item::Profile) => {
                let n = mouse::Profile::ALL.len();
                let now = profile_index();
                let to = if act & RESET != 0 { 0 } else if back { (now + n - 1) % n } else { (now + 1) % n };
                set_profile(s, to);
            }
            Some(Item::ResetControls) => {
                if act & CONFIRM != 0 {
                    if !armed {
                        s.menu.note = Some(t("look.reset_controls.again").to_owned());
                    } else {
                        s.menu.note = Some(match mouse::reset_defaults() {
                            Ok(_) => t("look.reset_controls.done").to_owned(),
                            Err(e) => darner_core::i18n::format("look.mnk.not_saved", &[&e]),
                        });
                    }
                }
            }
            Some(&Item::Bind(i)) => {
                if act & CONFIRM != 0 {
                    if mouse::live_enabled() {
                        menu::start_rebind(s, i);
                        s.menu.note = Some(t("look.bind.listening").to_owned());
                    } else {
                        s.menu.note = Some(t("look.bind.needs_mnk").to_owned());
                    }
                }
            }
            Some(&Item::Opt(o)) => match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
                Some(var) => s.menu.note = Some(darner_core::i18n::format("menu.note.fixed_by_env", &[&var])),
                None if act & RESET != 0 => menu::change(s, o, None),
                None => {
                    let count = s.opts[o].def.choices.len() + 1;
                    let now = menu::index(s.opts[o].wanted);
                    let next = if back { (now + count - 1) % count } else { (now + 1) % count };
                    menu::change(s, o, menu::pick(next));
                }
            },
            None => {}
        }
    } else if act & BACK != 0 {
        menu::close(s);
    }
}

/// Where the arrows take the cursor from QUICK's card `at` (of `cards`, three a line, the
/// tab's `len` rows after them): none when it is not a move (a card taken: only up and down
/// still move, and left and right change it).
fn card_move(editing: bool, act: u32, at: usize, cards: usize, len: usize) -> Option<usize> {
    const LINE: usize = 3;
    let line_start = at / LINE * LINE;
    if !editing && act & LEFT != 0 {
        return Some(if at > line_start { at - 1 } else { at });
    }
    if !editing && act & RIGHT != 0 {
        return Some(if at + 1 < (line_start + LINE).min(cards) { at + 1 } else { at });
    }
    if editing && act & (UP | DOWN) != 0 {
        return Some(at);
    }
    if act & UP != 0 {
        return Some(if at >= LINE { at - LINE } else { len - 1 });
    }
    if act & DOWN != 0 {
        let next_line = line_start + LINE;
        return Some(if at + LINE < cards {
            at + LINE
        } else if next_line < cards {
            cards - 1
        } else {
            cards.min(len - 1)
        });
    }
    None
}

/// A row's control at the right of the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    /// Off or on, as a switch.
    Switch(bool),
    /// One of a list: the value, its place ("2 / 5") and both arrows.
    Choice,
}

/// A line of the list as it is laid out.
#[derive(Clone)]
enum Line {
    Heading(String),
    /// An action, as a button under the list: its name.
    Action(String),
    Row { label: String, value: String, values: Vec<String>, control: Control, dim: bool, pending: bool },
}

/// What the picture shows, read from the state under its lock, so that the
/// painting (at the present) needs nothing of it.
#[derive(Clone)]
struct View {
    chinese: bool,
    title: String,
    tabs: Vec<String>,
    tab: usize,
    lines: Vec<Line>,
    picked: usize,
    help_title: String,
    help_text: String,
    options: Vec<(String, bool)>,
    /// The option the cursor is on while a value is chosen from the list.
    pub(super) choosing: Option<usize>,
    notes: Vec<String>,
    foot_note: Option<String>,
    pad: bool,
    /// The pad is a PlayStation one: its buttons' names (Cross, Circle, L1...) are shown.
    playstation: bool,
    /// A QUICK card is taken (`Place::editing`).
    editing: bool,
    ask_reset: bool,
    /// The tab under the mouse (lit).
    hover_tab: Option<usize>,
    /// The list's first row (`dmenu::MenuView::top`).
    top: Option<(usize, bool)>,
    see: u8,
    /// The text's own scale (letters and button prompts, not the layout).
    text: f32,
    words: Words,
    /// Per line: the tags beside its value.
    tags: Vec<Vec<(String, dmenu::Mark)>>,
    /// QUICK's cards (`dmenu::MenuView::quick`), the search's words, and the cards beside the values.
    quick: usize,
    search: Option<String>,
    live: Option<dmenu::Live>,
    waiting: Option<dmenu::Waiting>,
}

/// The look's own words in the language shown.
#[derive(Clone)]
struct Words {
    buttons: [(String, char); 5],
    reset_title: String,
    reset_text: String,
    yes: String,
    no: String,
}

fn upper(text: &str, chinese: bool) -> String {
    if chinese { text.to_owned() } else { text.to_uppercase() }
}

/// The sizes of the new look's text: kept value, message key, scale (as Darner's).
const TEXTS: [(&str, &str, f32); 4] =
    [("small", "look.text.small", 1.0), ("medium", "look.text.medium", 1.12), ("large", "look.text.large", 1.25), ("xlarge", "look.text.xlarge", 1.4)];

fn text_size(s: &State) -> (&'static str, &'static str, f32) {
    let kept = menu::value(s, "text");
    TEXTS.iter().copied().find(|t| Some(t.0) == kept.as_deref()).unwrap_or(TEXTS[0])
}

/// The text size kept in the menu's file, by its name (`small` when none).
pub(super) fn text_name(s: &State) -> &'static str {
    text_size(s).0
}

/// The names of the text sizes, the default first.
pub(super) fn text_names() -> Vec<&'static str> {
    TEXTS.iter().map(|t| t.0).collect()
}

fn heap_name(mb: Option<u32>) -> String {
    match mb {
        Some(mb) => format!("{mb} MiB"),
        None => format!("512 MiB ({})", t("look.heap.driver_default")),
    }
}

fn console_name(series_s: bool) -> &'static str {
    if series_s { "Xbox Series S" } else { "Xbox Series X" }
}

fn view(s: &State) -> View {
    let chinese = darner_core::i18n::language().starts_with("zh");
    let tabs = tabs(s);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    let console_words = [console_name(false).to_owned(), console_name(true).to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    let mut line_items: Vec<(usize, Item)> = Vec::new();
    for section in &tabs[tab].sections {
        let buttons = section.title == ACTIONS;
        if section.title == RESULTS {
            let words = s.menu.look.search.clone().unwrap_or_default();
            let found = darner_core::i18n::format("look.search.found", &[&section.items.len(), &words.trim()]);
            lines.push(Line::Heading(upper(&found, chinese)));
        } else if !buttons {
            lines.push(Line::Heading(upper(t(section.title), chinese)));
        }
        for item in &section.items {
            if n == at {
                picked = lines.len();
            }
            n += 1;
            if !buttons {
                line_items.push((lines.len(), *item));
            }
            let line = match *item {
                Item::Export => Line::Row {
                    label: t("look.share.export.label").to_owned(),
                    value: t("look.share.export.value").to_owned(),
                    values: vec![t("look.share.export.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Import => Line::Row {
                    label: t("look.share.import.label").to_owned(),
                    value: t("look.share.import.value").to_owned(),
                    values: vec![t("look.share.import.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Restart(key) => Line::Row {
                    label: t(&format!("{key}.label")).to_owned(),
                    value: t(&format!("{key}.value")).to_owned(),
                    values: vec![t(&format!("{key}.value")).to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Folder(cache) => {
                    let choices = super::tools::folder_choices(cache);
                    let fixed = super::tools::folder_fixed(cache);
                    let pending = !fixed && super::tools::folder_pending(cache);
                    pending_any |= pending;
                    let value = if fixed { super::tools::folder_in_use(cache) } else { choices[super::tools::folder_at(cache, &choices)].1.clone() };
                    Line::Row {
                        label: t(if cache { "look.cache_folder.label" } else { "look.home_folder.label" }).to_owned(),
                        values: if fixed { vec![value.clone()] } else { choices.into_iter().map(|c| c.1).collect() },
                        value,
                        control: Control::Choice,
                        dim: fixed,
                        pending,
                    }
                }
                item @ (Item::ResetAll | Item::ExportSave | Item::ImportSave | Item::AutoDetect | Item::ZipLogs | Item::AddPlayer | Item::SwitchPlayer | Item::Close | Item::SaveQuit | Item::SaveNow) => {
                    let key = tools_action(item).unwrap_or_default();
                    Line::Row {
                        label: t(&format!("{key}.label")).to_owned(),
                        value: t(&format!("{key}.value")).to_owned(),
                        values: vec![t(&format!("{key}.value")).to_owned()],
                        control: Control::Choice,
                        dim: false,
                        pending: false,
                    }
                }
                Item::KeyboardDriving => {
                    let on = mouse::keyboard_driving_wanted();
                    let pending = on != crate::vehicle::keyboard_driving();
                    pending_any |= pending;
                    Line::Row {
                        label: t("controls.keyboard_driving.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: false,
                        pending,
                    }
                }
                Item::Mnk => {
                    let on = mouse::live_enabled();
                    Line::Row {
                        label: t("look.mnk.label").to_owned(),
                        value: t(if on { "menu.choice.on" } else { "menu.choice.off" }).to_owned(),
                        values: vec![t("menu.choice.off").to_owned(), t("menu.choice.on").to_owned()],
                        control: Control::Switch(on),
                        dim: mnk_fixed().is_some(),
                        pending: false,
                    }
                }
                Item::Profile => {
                    let values: Vec<String> = mouse::Profile::ALL.iter().map(|&p| profile_name(p).to_owned()).collect();
                    Line::Row {
                        label: t("look.profile.label").to_owned(),
                        value: values[profile_index()].clone(),
                        values,
                        control: Control::Choice,
                        dim: !mouse::live_enabled(),
                        pending: false,
                    }
                }
                Item::ResetControls => Line::Row {
                    label: t("look.reset_controls.label").to_owned(),
                    value: t("look.reset_controls.value").to_owned(),
                    values: vec![t("look.reset_controls.value").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Bind(i) => {
                    let value = if menu::rebinding(s) == Some(i) { t("look.bind.press").to_owned() } else { binding_shown(i) };
                    Line::Row {
                        label: t(&format!("look.bind.{}", mouse::CONTROLS[i].key)).to_owned(),
                        values: vec![value.clone()],
                        value,
                        control: Control::Choice,
                        // Darner's: the keys play only with mouse and keyboard on.
                        dim: !mouse::live_enabled(),
                        pending: false,
                    }
                }
                Item::Text => Line::Row {
                    label: t("look.text.label").to_owned(),
                    value: t(text_size(s).1).to_owned(),
                    values: TEXTS.iter().map(|x| t(x.1).to_owned()).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Heap => {
                    let read = super::extra::heap();
                    let pending = super::extra::asked().is_some_and(|a| Some(Some(a)) != read);
                    pending_any |= pending;
                    let shown = super::extra::asked().map(Some).or(read);
                    Line::Row {
                        label: t("look.heap.label").to_owned(),
                        value: shown.map_or_else(|| t("look.heap.unknown").to_owned(), heap_name),
                        values: super::extra::HEAPS.iter().map(|&mb| heap_name(Some(mb))).collect(),
                        control: Control::Choice,
                        dim: read.is_none(),
                        pending,
                    }
                }
                Item::Start(i) => {
                    let o = &super::extra::STARTS[i];
                    let at = super::picture::current(s, i);
                    let fixed = super::extra::fixed(i);
                    let values: Vec<String> = o.values.iter().map(|v| super::picture::value_name(o.key, v.0, v.1)).collect();
                    let off_on = o.values.len() == 2 && o.values.iter().all(|v| v.1.starts_with("menu.choice.o"));
                    Line::Row {
                        label: t(&format!("look.start.{}.label", o.key)).to_owned(),
                        value: if o.key == "sensitivity" { format!("{:.2}", mouse::look_sensitivity()) } else { values[at].clone() },
                        control: if off_on { Control::Switch(o.values[at].0 == "1") } else { Control::Choice },
                        values,
                        dim: fixed || waiting(s, i).is_some(),
                        pending: false,
                    }
                }
                Item::See => Line::Row {
                    label: t("look.see.label").to_owned(),
                    value: format!("{} %", menu::see(s)),
                    values: menu::SEES.iter().map(|v| format!("{v} %")).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Console => {
                    let chosen = menu::series_s(s);
                    let running = crate::console::current() == crate::console::Console::SeriesS;
                    let pending = !menu::console_fixed() && chosen != running;
                    pending_any |= pending;
                    Line::Row {
                        label: t("look.console.label").to_owned(),
                        value: console_words[usize::from(chosen)].clone(),
                        values: console_words.to_vec(),
                        control: Control::Choice,
                        dim: menu::console_fixed(),
                        pending,
                    }
                }
                Item::Opt(o) => {
                    let opt = &s.opts[o];
                    let label = menu::setting_label(opt.def).to_owned();
                    match &opt.env {
                        Some((text, _)) => Line::Row {
                            label,
                            value: text.clone(),
                            values: vec![text.clone()],
                            control: Control::Choice,
                            dim: true,
                            pending: false,
                        },
                        None => {
                            let values: Vec<String> = std::iter::once(opt.display_text(None))
                                .chain((0..opt.def.choices.len()).map(|i| opt.display_text(Some(i))))
                                .collect();
                            let texts: Vec<&str> = opt.def.choices.iter().map(|c| c.text).collect();
                            let control = match opt.wanted {
                                Some(i) if texts == ["off", "on"] => Control::Switch(i == 1),
                                _ => Control::Choice,
                            };
                            let pending = opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_));
                            pending_any |= pending;
                            let values: Vec<String> = values.into_iter().enumerate().map(|(j, v)| with_size(s, opt, j.checked_sub(1), v)).collect();
                            let value = with_size(s, opt, opt.wanted, opt.display_text(opt.wanted));
                            Line::Row { label, value, values, control, dim: unused(s, opt), pending }
                        }
                    }
                }
            };
            lines.push(match line {
                Line::Row { label, .. } if buttons => Line::Action(if chinese { label } else { label.to_uppercase() }),
                line => line,
            });
        }
    }
    let (help_title, help_text, options, mut notes) = match list.get(at) {
        Some(Item::Export) => (
            t("look.share.export.label").to_owned(),
            darner_core::i18n::format("look.share.export.about", &[&super::share::FILE_NAME]),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Import) => (
            t("look.share.import.label").to_owned(),
            t("look.share.import.about").to_owned(),
            Vec::new(),
            vec![t("look.share.effect").to_owned()],
        ),
        Some(Item::Restart(key)) => (
            t(&format!("{key}.label")).to_owned(),
            t(&format!("{key}.about")).to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(&Item::Folder(cache)) => {
            let key = if cache { "look.cache_folder" } else { "look.home_folder" };
            let choices = super::tools::folder_choices(cache);
            let at = super::tools::folder_at(cache, &choices);
            let mut notes = vec![t("look.console.next").to_owned()];
            if super::tools::folder_fixed(cache) {
                notes.push(darner_core::i18n::format("look.folder.fixed", &[&if cache { "DARNER_CACHE_DIR" } else { "DARNER_HOME" }]));
            }
            notes.push(format!("	{}", darner_core::i18n::format("look.folder.in_use", &[&super::tools::folder_in_use(cache)])));
            (
                t(&format!("{key}.label")).to_owned(),
                t(&format!("{key}.about")).to_owned(),
                choices.into_iter().enumerate().map(|(j, c)| (c.1, j == at)).collect(),
                notes,
            )
        }
        Some(&item @ (Item::ResetAll | Item::ExportSave | Item::ImportSave | Item::AutoDetect | Item::ZipLogs | Item::AddPlayer | Item::SwitchPlayer | Item::Close | Item::SaveQuit | Item::SaveNow)) => {
            let key = tools_action(item).unwrap_or_default();
            (t(&format!("{key}.label")).to_owned(), t(&format!("{key}.about")).to_owned(), Vec::new(), Vec::new())
        }
        Some(Item::KeyboardDriving) => (
            t("controls.keyboard_driving.label").to_owned(),
            t("controls.about.keyboard_driving").to_owned(),
            vec![
                (t("menu.choice.off").to_owned(), !mouse::keyboard_driving_wanted()),
                (t("menu.choice.on").to_owned(), mouse::keyboard_driving_wanted()),
            ],
            Vec::new(),
        ),
        Some(Item::Mnk) => {
            let on = mouse::live_enabled();
            let mut notes = vec![t("look.mnk.now").to_owned()];
            if let Some(var) = mnk_fixed() {
                notes.push(darner_core::i18n::format("look.start.fixed_by", &[&var]));
            }
            (
                t("look.mnk.label").to_owned(),
                t("look.mnk.about").to_owned(),
                vec![(t("menu.choice.off").to_owned(), !on), (t("menu.choice.on").to_owned(), on)],
                notes,
            )
        }
        Some(Item::Profile) => (
            t("look.profile.label").to_owned(),
            t("look.profile.about").to_owned(),
            mouse::Profile::ALL.iter().map(|&p| (profile_name(p).to_owned(), p == mouse::profile())).collect(),
            vec![t("look.bind.saved").to_owned()],
        ),
        Some(Item::ResetControls) => (
            t("look.reset_controls.label").to_owned(),
            t("look.reset_controls.about").to_owned(),
            Vec::new(),
            vec![t("look.bind.saved").to_owned()],
        ),
        Some(&Item::Bind(i)) => {
            let mut notes = vec![t("look.bind.saved").to_owned()];
            if !mouse::live_enabled() {
                notes.push(t("look.bind.needs_mnk").to_owned());
            }
            (
                t(&format!("look.bind.{}", mouse::CONTROLS[i].key)).to_owned(),
                t("look.bind.about").to_owned(),
                vec![(binding_shown(i), true)],
                notes,
            )
        }
        Some(Item::Text) => (
            t("look.text.label").to_owned(),
            t("look.text.about").to_owned(),
            TEXTS.iter().map(|x| (t(x.1).to_owned(), x.0 == text_size(s).0)).collect(),
            Vec::new(),
        ),
        Some(Item::Heap) => {
            let read = super::extra::heap();
            let mut notes = vec![t("look.heap.admin").to_owned()];
            if read.is_none() {
                notes.push(t("look.heap.unknown").to_owned());
            }
            if let Some(a) = super::extra::asked() {
                notes.push(format!("\t{}", darner_core::i18n::format("look.heap.asked", &[&heap_name(Some(a))])));
            }
            (
                t("look.heap.label").to_owned(),
                t("look.heap.about").to_owned(),
                super::extra::HEAPS.iter().map(|&mb| (heap_name(Some(mb)), read == Some(Some(mb)))).collect(),
                notes,
            )
        }
        Some(&Item::Start(i)) => {
            let o = &super::extra::STARTS[i];
            let at = super::picture::current(s, i);
            let mut notes = if super::picture::live(o.key) || matches!(
                o.key,
                "display_mode"
                    | "graphics_preset"
                    | "ds_trigger_strength"
                    | "ds_lightbar"
                    | "haptics_gain"
                    | "fps_line"
                    | "what_limits_fps"
                    | "map_key_speed"
                    | "sensitivity" | "invert_y" | "vehicle_auto_center" | "wheel_invert" | "lmb_melee"
            ) || o.key.starts_with("panel_")
                || o.key.starts_with("stats_")
                || super::lighting::live(o.key)
                || super::lighting::locked(o.key)
                || (o.key == "ds_haptics" && crate::modules::gameinput::dualsense_haptics_live())
            {
                Vec::new()
            } else {
                vec![t("look.console.next").to_owned()]
            };
            if super::extra::fixed(i) {
                notes.push(darner_core::i18n::format("look.start.fixed_by", &[&o.first.unwrap_or("")]));
            }
            if o.key == "controls" {
                // Darner's fourth value, which the row's text came before.
                notes.push(t("look.controls.dualsense_about").to_owned());
            }
            if o.key == "native_mouse" && !mouse::live_enabled() {
                notes.push(t("look.native_mouse.needs_mnk").to_owned());
            }
            if o.key == "mouse_capture" && !mouse::live_enabled() {
                notes.push(t("look.mouse_capture.needs_mnk").to_owned());
            }
            if let Some(note) = waiting(s, i) {
                notes = vec![t(note).to_owned()];
            }
            (
                t(&format!("look.start.{}.label", o.key)).to_owned(),
                t(&format!("look.start.{}.about", o.key)).to_owned(),
                o.values.iter().enumerate().map(|(j, v)| (super::picture::value_name(o.key, v.0, v.1), j == at)).collect(),
                notes,
            )
        }
        Some(Item::See) => (
            t("look.see.label").to_owned(),
            t("look.see.about").to_owned(),
            menu::SEES.iter().map(|&v| (format!("{v} %"), v == menu::see(s))).collect(),
            Vec::new(),
        ),
        Some(Item::Console) => {
            let chosen = menu::series_s(s);
            let running = crate::console::current() == crate::console::Console::SeriesS;
            let mut notes = vec![t("look.console.next").to_owned()];
            if menu::console_fixed() {
                notes.push(t("look.console.cli").to_owned());
            }
            notes.push(format!("\t{}", darner_core::i18n::format("menu.status.this_run", &[&console_name(running)])));
            (
                t("look.console.label").to_owned(),
                t("look.console.about").to_owned(),
                vec![(console_words[0].clone(), !chosen), (console_words[1].clone(), chosen)],
                notes,
            )
        }
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            // The default named for whose it is: the game's or the layer's.
            let layer = opt.def.target.layer_default().is_some();
            let short = darner_core::i18n::text(if layer { "menu.value.default" } else { "menu.value.title" });
            let shown = opt.display_text(None);
            let whose = t(if layer { "look.default.layer_name" } else { "look.default.title_name" });
            // "Default (Darner): DLSS ...", the value known after a colon.
            let detail = shown.strip_prefix(short).map(str::trim).and_then(|d| d.strip_prefix('(')).and_then(|d| d.strip_suffix(')'));
            let default_text = match detail {
                Some(d) if !d.is_empty() => format!("{whose}: {d}"),
                _ => whose.to_owned(),
            };
            let mut options = vec![(with_size(s, opt, None, default_text), opt.wanted.is_none())];
            options.extend((0..opt.def.choices.len()).map(|i| (with_size(s, opt, Some(i), opt.display_text(Some(i))), opt.wanted == Some(i))));
            let mut notes = Vec::new();
            if matches!(opt.def.key, "scaling_mode" | "upscaler_mode") {
                let (w, h) = output_size(s);
                notes.push(darner_core::i18n::format("look.res.output", &[&format!("{w} × {h}")]));
                if unused(s, opt) {
                    notes.push(t(if opt.def.key == "scaling_mode" { "look.res.unused_upscaler" } else { "look.res.needs_upscaler" }).to_owned());
                }
            }
            match (&opt.env, opt.def.env) {
                (Some((text, _)), Some(var)) => notes.push(darner_core::i18n::format("menu.effect.env", &[&var, text])),
                _ => {
                    let when = opt.when(s.live);
                    let soon = matches!(when, When::Now | When::Reset);
                    let running = if opt.wanted != opt.running && !soon {
                        darner_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    // A line after a tab: plain help under the pink note, in white.
                    notes.push(format!("{}\t{running}", super::file::when_localized(when)));
                }
            }
            if opt.env.is_none() {
                // What the first value, the default, is.
                let key = if opt.def.target.layer_default().is_some() { "look.default.layer" } else { "look.default.title" };
                notes.push(format!("	{}", t(key)));
            }
            if s.manager.is_none() && opt.def.target.in_block() {
                notes.push(t("menu.status.no_hooks").to_owned());
            }
            (menu::setting_label(opt.def).to_owned(), menu::setting_about(opt.def).to_owned(), options, notes)
        }
        None => (String::new(), String::new(), Vec::new(), Vec::new()),
    };
    // An untested option of the title's: its effect here is not known.
    if matches!(list.get(at), Some(&Item::Opt(o)) if s.opts[o].def.page == Page::Untested) {
        notes.push(format!("\t{}", t("menu.page_about.untested")));
    }
    let foot_note = match &s.menu.note {
        Some(note) => Some(note.clone()),
        None if pending_any => Some(t("look.pending_restart").to_owned()),
        None => None,
    };
    // The tags beside the values: the tab a search result is in, untested, waiting for a
    // restart, listening for a key, and a key two controls share (that did not by default).
    let bound: Vec<String> = (0..mouse::CONTROLS.len()).map(binding_shown).collect();
    let unbound = t("look.bind.none");
    let mut tags = vec![Vec::new(); lines.len()];
    for &(line, item) in &line_items {
        let mut row: Vec<(String, dmenu::Mark)> = Vec::new();
        if tabs[tab].name == SEARCH
            && let Some(home) = tabs.iter().find(|t_| {
                t_.name != QUICK && t_.name != SEARCH && t_.sections.iter().any(|sec| sec.title != ACTIONS && sec.items.contains(&item))
            })
        {
            row.push((upper(t(home.name), chinese), dmenu::Mark::Quiet));
        }
        match item {
            Item::Opt(o) if s.opts[o].def.page == Page::Untested => row.push((upper(t("look.tag.untested"), chinese), dmenu::Mark::Quiet)),
            Item::Bind(i) if menu::rebinding(s) == Some(i) => row.push((upper(t("look.tag.listening"), chinese), dmenu::Mark::Info)),
            Item::Bind(i) if bound[i] != unbound => {
                let clash = (0..bound.len()).find(|&j| {
                    j != i && bound[j] == bound[i] && mouse::CONTROLS[j].default_text != mouse::CONTROLS[i].default_text
                });
                if let Some(j) = clash {
                    let other = t(&format!("look.bind.{}", mouse::CONTROLS[j].key)).to_owned();
                    row.push((upper(&darner_core::i18n::format("look.tag.same_key", &[&other]), chinese), dmenu::Mark::Bad));
                }
            }
            _ => {}
        }
        if matches!(lines.get(line), Some(Line::Row { pending: true, .. })) {
            row.push((upper(t("look.tag.restart"), chinese), dmenu::Mark::Warn));
        }
        tags[line] = row;
    }
    // QUICK's cards: its first section's rows.
    let quick = if tabs[tab].name == QUICK { tabs[tab].sections.first().map_or(0, |sec| sec.items.len()) } else { 0 };
    let mut view = View {
        tags,
        quick,
        search: s.menu.look.search.clone(),
        live: live_card(chinese),
        waiting: waiting_card(s, &tabs, chinese),
        hover_tab: s.menu.look.hover_tab,
        top: s.menu.look.top.filter(|&(t, ..)| t == tab).map(|(_, top, free)| (top, free)),
        chinese,
        title: t("look.title").to_owned(),
        tabs: tabs.iter().map(|t_| upper(t(t_.name), chinese)).collect(),
        tab,
        lines,
        picked,
        help_title: upper(&help_title, chinese),
        help_text,
        options,
        choosing: s.menu.look.choosing,
        notes,
        foot_note,
        pad: s.menu.look.pad,
        playstation: s.menu.look.pad && crate::modules::gameinput::playstation_pad_present(),
        editing: s.menu.look.editing,
        ask_reset: s.menu.look.ask_reset,
        see: menu::see(s),
        text: text_size(s).2,
        words: Words {
            buttons: [
                (upper(t("look.foot.reset_all"), chinese), 'Y'),
                (upper(t("look.foot.reset_default"), chinese), 'X'),
                (upper(t("look.foot.switch_tab"), chinese), 'T'),
                (upper(t("look.foot.select"), chinese), 'A'),
                (upper(t("look.foot.back"), chinese), 'B'),
            ],
            reset_title: upper(t("look.reset.title"), chinese),
            reset_text: t("look.reset.text").to_owned(),
            yes: upper(t("look.reset.yes"), chinese),
            no: upper(t("look.reset.no"), chinese),
        },
    };
    // IMPORT SAVE's or AUTO-DETECT's list in place of the tab's rows (Darner's lists).
    if let Some(list) = super::tools::list_view(s) {
        view.lines = std::iter::once(Line::Heading(upper(&list.title, chinese)))
            .chain(list.rows.into_iter().map(|(label, value)| Line::Row {
                label,
                values: vec![value.clone()],
                value,
                control: Control::Choice,
                dim: false,
                pending: false,
            }))
            .collect();
        view.picked = list.picked + 1;
        view.help_title = upper(&list.about_title, chinese);
        view.help_text = list.about;
        view.options = Vec::new();
        view.notes = Vec::new();
        view.choosing = None;
        view.tags = vec![Vec::new(); view.lines.len()];
        view.quick = 0;
    }
    view
}

/// What the game runs at now, for the card beside the values.
fn live_card(chinese: bool) -> Option<dmenu::Live> {
    let (fps, busy, memory) = darner_gpu::overlay::perf::live();
    if fps.is_none() && memory.is_none() {
        return None;
    }
    let mut line = vec![t("look.live.fps").to_owned()];
    if let Some(busy) = busy {
        line.push(darner_core::i18n::format("look.live.busy", &[&format!("{busy:.0}")]));
    }
    let gb = |bytes: u64| format!("{:.1}", bytes as f64 / (1u64 << 30) as f64);
    let mut memory_line = memory.map_or_else(String::new, |(used, budget)| {
        darner_core::i18n::format("look.live.memory", &[&gb(used), &gb(budget)])
    });
    if let Some(Some(mb)) = super::extra::heap() {
        if !memory_line.is_empty() {
            memory_line.push_str(" · ");
        }
        memory_line.push_str(&darner_core::i18n::format("look.live.heap", &[&format!("{mb} MiB")]));
    }
    Some(dmenu::Live {
        title: upper(t("look.live.title"), chinese),
        figure: fps.map_or_else(|| "--".to_owned(), |f| format!("{f:.0}")),
        line: line.join(" · "),
        memory: memory.filter(|&(_, budget)| budget > 0).map(|(used, budget)| used as f32 / budget as f32),
        memory_line,
    })
}

/// The rows changed that wait for a restart, in every tab, for the card beside the values.
fn waiting_card(s: &State, tabs: &[Tab], chinese: bool) -> Option<dmenu::Waiting> {
    let mut rows: Vec<String> = Vec::new();
    let mut seen: Vec<Item> = Vec::new();
    for item in tabs.iter().flat_map(|t_| t_.sections.iter()).flat_map(|sec| sec.items.iter().copied()) {
        if seen.contains(&item) {
            continue;
        }
        seen.push(item);
        let pending = match item {
            Item::Opt(o) => {
                let opt = &s.opts[o];
                opt.env.is_none() && opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_))
            }
            Item::Heap => {
                let read = super::extra::heap();
                super::extra::asked().is_some_and(|a| Some(Some(a)) != read)
            }
            Item::Console => {
                !menu::console_fixed() && menu::series_s(s) != (crate::console::current() == crate::console::Console::SeriesS)
            }
            Item::Folder(cache) => !super::tools::folder_fixed(cache) && super::tools::folder_pending(cache),
            _ => false,
        };
        if pending {
            rows.push(label_of(s, item));
        }
    }
    if rows.is_empty() {
        return None;
    }
    Some(dmenu::Waiting {
        title: upper(t("look.waiting.title"), chinese),
        rows,
        how: t("look.waiting.how").to_owned(),
    })
}

fn opt_of<'a>(s: &'a State, key: &str) -> Option<&'a super::Opt> {
    s.opts.iter().find(|o| o.def.key == key)
}

/// The value an option has in the file (the environment's first), if any.
fn value_of(opt: &super::Opt) -> Option<f64> {
    match &opt.env {
        Some((_, v)) => Some(*v),
        None => opt.wanted.map(|i| opt.def.choices[i].value),
    }
}

/// The output size chosen (at the next start), else the console's default.
fn output_size(s: &State) -> (u32, u32) {
    match opt_of(s, "resolution").and_then(value_of) {
        Some(v) => darner_game::settings::size_of(v),
        None if crate::console::current() == crate::console::Console::SeriesS => (1920, 1080),
        None => (3840, 2160),
    }
}

/// Whether DLSS or FSR upscales (the default is the layer's DLSS or FSR).
fn upscaler_on(s: &State) -> bool {
    opt_of(s, "upscaler").and_then(value_of).is_none_or(|v| v != 0.0)
}

/// Whether the option does nothing as the others stand.
fn unused(s: &State, opt: &super::Opt) -> bool {
    match opt.def.key {
        "scaling_mode" => upscaler_on(s),
        "upscaler_mode" => !upscaler_on(s),
        _ => false,
    }
}

/// The render size of a value of the render scale or of the upscaler's mode,
/// after its name: "2/3 · 1280 × 720".
fn with_size(s: &State, opt: &super::Opt, pick: Option<usize>, text: String) -> String {
    let (w, h) = output_size(s);
    let size = match opt.def.key {
        "scaling_mode" => {
            let i = match pick {
                Some(i) => Some(i),
                None => opt.title.map(|v| v as usize),
            };
            i.and_then(|i| opt.def.choices.get(i)).and_then(|c| {
                let (a, b) = c.text.split_once('/')?;
                let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
                Some(((w as f64 * a / b).round() as u32, (h as f64 * a / b).round() as u32))
            })
        }
        "upscaler_mode" => {
            let r = match &opt.env {
                Some((_, v)) => *v,
                None => pick.map_or(0.5, |i| opt.def.choices[i].value),
            };
            let side = |x: u32| (((x as f64 * r) / 16.0).round() as u32 * 16).max(16);
            Some((side(w), side(h)))
        }
        _ => None,
    };
    match size {
        Some((a, b)) => format!("{text} · {a} × {b}"),
        None => text,
    }
}

/// Shows the menu as it stands in the new look, from the next present on.
/// False if it cannot be (the caller shows the classic panel).
/// The size [`show`] first paints the menu at, to learn whether it can be painted.
const PROBE: (u32, u32) = (1280, 720);

pub(super) fn show(s: &State) -> bool {
    if s.opts.is_empty() {
        return false;
    }
    let v = view(s);
    // A first painting here tells whether GDI paints at all: at 1280x720, the
    // smallest picture Darner's box is laid out for (below 200 lines it is not
    // painted, so a smaller try would always fall back to the classic panel).
    // `fits`, not `paint`: the trial must not move where clicks land.
    if !dmenu::fits(&darner_view(&v), PROBE.0, PROBE.1) {
        return false;
    }
    darner_gpu::overlay::show_painted(Arc::new(move |w, h| paint(&v, w, h)));
    true
}

// ---------------------------------------------------------------- painting

/// The keys a foot word stands for: on the keyboard, and on a pad (the words' order:
/// reset all, reset to default, switch tab, select, back).
const KEYBOARD_KEYS: [&str; 5] = ["F", "SPACE", "Q/E", "ENTER", "ESC"];
const PAD_KEYS: [&str; 5] = ["Y", "X", "LB/RB", "A", "B"];
const PLAYSTATION_KEYS: [&str; 5] = ["TRIANGLE", "SQUARE", "L1/R1", "CROSS", "CIRCLE"];

/// The menu as Darner draws it (`darner_gpu::overlay::dmenu`): the look's view in its terms.
fn darner_view(v: &View) -> dmenu::MenuView {
    let off_words = [t("menu.choice.off"), t("menu.value.default"), t("menu.value.title")];
    let rows = v
        .lines
        .iter()
        .enumerate()
        .map(|(n, line)| match line {
            Line::Heading(name) => dmenu::MenuRow::Heading(name.clone()),
            Line::Action(name) => dmenu::MenuRow::Action(name.clone()),
            Line::Row { label, value, values, control, dim, pending } => {
                let toggle = match control {
                    Control::Switch(on) => Some(*on),
                    Control::Choice => None,
                };
                let tone = match toggle {
                    Some(true) => dmenu::Tone::On,
                    Some(false) => dmenu::Tone::Off,
                    None if off_words.iter().any(|w| !w.is_empty() && value.starts_with(w)) => dmenu::Tone::Off,
                    None if values.len() >= 2 => dmenu::Tone::Choice,
                    None => dmenu::Tone::Plain,
                };
                let place = (toggle.is_none() && values.len() >= 2)
                    .then(|| values.iter().position(|x| x == value).map(|i| (i + 1, values.len())))
                    .flatten();
                let label = if v.chinese { label.clone() } else { label.to_uppercase() };
                let value = if v.chinese { value.clone() } else { value.to_uppercase() };
                let tags = v.tags.get(n).cloned().unwrap_or_default();
                dmenu::MenuRow::Setting { label, value, tone, toggle, place, pending: *pending, dim: *dim, tags }
            }
        })
        .collect();
    let keys = if v.playstation {
        PLAYSTATION_KEYS
    } else if v.pad {
        PAD_KEYS
    } else {
        KEYBOARD_KEYS
    };
    // The keys in the boxes at either end of the tabs.
    let (prev_key, next_key) = match keys[2].split_once('/') {
        Some((a, b)) => (a.to_owned(), b.to_owned()),
        None => ("Q".to_owned(), "E".to_owned()),
    };
    // The tab keys are in the boxes at either end of the tabs: not repeated in the hint.
    let hint = v
        .words
        .buttons
        .iter()
        .zip(keys)
        .enumerate()
        .filter(|&(n, _)| n != 2)
        .rev()
        .map(|(_, ((word, _), key))| format!("{key} {word}"))
        .collect::<Vec<_>>()
        .join("   ");
    let notes = v.notes.clone();
    dmenu::MenuView {
        title: v.title.clone(),
        hint,
        // The search's results are a tab of their own, not drawn in the strip.
        tabs: if v.search.is_some() { v.tabs[..v.tabs.len().saturating_sub(1)].to_vec() } else { v.tabs.clone() },
        tab: v.tab,
        hover_tab: v.hover_tab,
        top: v.top,
        rows,
        picked: v.picked,
        about_title: v.help_title.clone(),
        about: v.help_text.clone(),
        values: v.options.clone(),
        choosing: v.choosing,
        notes,
        note: v.foot_note.clone().unwrap_or_default(),
        build: darner_gpu::build_name().to_owned(),
        question: v.ask_reset.then(|| dmenu::Question {
            title: v.words.reset_title.clone(),
            text: v.words.reset_text.clone(),
            yes: format!("{}  {}", keys[3], v.words.yes),
            no: format!("{}  {}", keys[4], v.words.no),
        }),
        see: v.see,
        text: v.text,
        quick: v.quick,
        search: v.search.clone(),
        search_hint: t("look.search.hint").to_owned(),
        live: v.live.clone(),
        waiting: v.waiting.clone(),
        prev_key,
        next_key,
        editing: v.editing,
    }
}

/// The menu's picture for an output `w` x `h`, as Darner draws it.
fn paint(v: &View, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    dmenu::paint(&darner_view(v), w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key the layout names, with its `+`/`*` mark taken off.
    fn layout_keys() -> Vec<&'static str> {
        LAYOUT.iter().flat_map(|(_, sections)| sections.iter()).flat_map(|(_, keys)| keys.iter()).map(|k| k.trim_start_matches(['+', '*'])).collect()
    }

    /// Nothing falls into "Other": every tested setting of the title is in a
    /// Darner tab.
    #[test]
    fn every_tested_setting_has_a_place_in_the_layout() {
        let keys = layout_keys();
        let missing: Vec<&str> = darner_game::settings::SETTINGS
            .iter()
            .filter(|o| o.page == Page::Picture && !keys.contains(&o.key))
            .map(|o| o.key)
            .collect();
        assert!(missing.is_empty(), "not in any tab: {missing:?}");
    }

    /// A title setting the layout names exists, tested or untested (an untested one named here
    /// is drawn in its section, not in the untested group).
    #[test]
    fn every_named_title_setting_exists() {
        let keys = layout_keys();
        assert!(keys.contains(&"reflection_quality"));
        let rq = darner_game::settings::SETTINGS.iter().find(|o| o.key == "reflection_quality").expect("reflection_quality");
        assert!(matches!(rq.page, Page::Picture | Page::Untested));
    }

    /// Every start row (Darner's rows and the base's) is shown in a tab.
    #[test]
    fn every_start_row_has_a_place_in_the_layout() {
        let keys = layout_keys();
        let missing: Vec<&str> = super::super::extra::STARTS.iter().map(|o| o.key).filter(|k| !keys.contains(k)).collect();
        assert!(missing.is_empty(), "not in any tab: {missing:?}");
    }

    #[test]
    fn the_mouse_is_scaled_from_the_window_to_the_output() {
        assert_eq!(client_to_output((0, 0), (1280, 720), (2560, 1440)), Some((0, 0)));
        assert_eq!(client_to_output((640, 360), (1280, 720), (2560, 1440)), Some((1280, 720)));
        assert_eq!(client_to_output((1279, 719), (1280, 720), (2560, 1440)), Some((2558, 1438)));
        assert_eq!(client_to_output((1280, 10), (1280, 720), (2560, 1440)), None);
        assert_eq!(client_to_output((-1, 10), (1280, 720), (2560, 1440)), None);
        assert_eq!(client_to_output((1, 1), (0, 720), (2560, 1440)), None);
    }

    #[test]
    fn actions_are_buttons_and_nothing_else_is() {
        assert!(is_action(&Item::Restart("look.preload")));
        assert!(is_action(&Item::Export));
        assert!(!is_action(&Item::Start(0)));
    }

    #[test]
    fn untested_tabs() {
        assert_eq!(untested_tab("shadow_soft_shadows"), 1);
        assert_eq!(untested_tab("rt_local_shadows"), 1);
        assert_eq!(untested_tab("water_quality"), 3);
        assert_eq!(untested_tab("texture_distance_hd_models"), 2);
        assert_eq!(untested_tab("object_detail_distance"), 2);
        assert_eq!(untested_tab("lighting_quality"), 0);
    }

    /// QUICK is the first tab, and each of its cards is a copy of a row with a place of its
    /// own in another tab (QUICK is a shortcut, never a row's only home).
    #[test]
    fn quick_cards_move_three_a_line_and_a_taken_card_keeps_left_and_right() {
        // Six cards (two lines), then four list rows: ten rows.
        assert_eq!(card_move(false, RIGHT, 0, 6, 10), Some(1));
        assert_eq!(card_move(false, RIGHT, 2, 6, 10), Some(2), "the end of a line");
        assert_eq!(card_move(false, LEFT, 3, 6, 10), Some(3), "the start of a line");
        assert_eq!(card_move(false, DOWN, 1, 6, 10), Some(4));
        assert_eq!(card_move(false, DOWN, 4, 6, 10), Some(6), "into the list under the cards");
        assert_eq!(card_move(false, UP, 4, 6, 10), Some(1));
        assert_eq!(card_move(false, UP, 1, 6, 10), Some(9), "round to the last row");
        // Five cards: down from the top line's end lands on the last card.
        assert_eq!(card_move(false, DOWN, 2, 5, 9), Some(4));
        // Taken: left and right are the value's (no move), up and down stay put.
        assert_eq!(card_move(true, RIGHT, 1, 6, 10), None);
        assert_eq!(card_move(true, LEFT, 1, 6, 10), None);
        assert_eq!(card_move(true, DOWN, 1, 6, 10), Some(1));
        assert_eq!(card_move(false, CONFIRM, 1, 6, 10), None);
    }

    #[test]
    fn quick_is_first_and_its_cards_live_in_other_tabs() {
        let (name, sections) = LAYOUT[0];
        assert_eq!(name, QUICK);
        let elsewhere: Vec<&str> = LAYOUT[1..].iter().flat_map(|(_, s)| s.iter()).flat_map(|(_, k)| k.iter().copied()).collect();
        for key in sections.iter().flat_map(|(_, k)| k.iter()) {
            assert!(elsewhere.contains(key), "{key} only on QUICK");
        }
        for key in [QUICK, SEARCH, "look.section.quick", "look.section.recent", "look.section.rt_shadows", "look.search.hint", "look.search.found", "look.waiting.title", "look.live.memory", "look.tag.same_key"] {
            assert!(darner_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
    }

    /// Darner's Advanced tab is the layout's last, after Tools, and every row
    /// of it is a start option with its label and description.
    #[test]
    fn the_advanced_tab_is_last_and_its_rows_are_start_options() {
        let (name, sections) = LAYOUT.last().expect("tabs");
        assert_eq!(*name, "look.tab.advanced");
        assert_eq!(LAYOUT[LAYOUT.len() - 2].0, "look.tab.tools");
        let keys: Vec<&str> = sections.iter().flat_map(|(_, keys)| keys.iter().copied()).collect();
        assert_eq!(keys.len(), super::super::advanced::WAITING.len() + super::super::advanced::WORKING.len());
        for k in keys {
            let key = k.strip_prefix('+').expect("a start option");
            assert!(super::super::extra::start(key).is_some(), "{key}");
            for part in ["label", "about"] {
                let id = format!("look.start.{key}.{part}");
                assert!(darner_core::i18n::lookup(&id).is_some(), "{id}");
            }
        }
    }

    #[test]
    fn controls_tab_includes_keyboard_driving_toggle() {
        let controls = LAYOUT
            .iter()
            .find(|(tab, _)| *tab == "look.tab.controls")
            .expect("controls tab");
        assert!(
            controls
                .1
                .iter()
                .any(|(_, items)| items.contains(&"*keyboard_driving"))
        );
    }

    #[test]
    fn controls_tab_has_every_darner_controls_row() {
        let controls = LAYOUT.iter().find(|(tab, _)| *tab == "look.tab.controls").expect("controls tab");
        let keys: Vec<&str> = controls.1.iter().flat_map(|(_, items)| items.iter().copied()).collect();
        for key in [
            "+controls",
            "*mnk",
            "+mouse_capture",
            "+english_keyboard",
            "+native_mouse",
            "+invert_y",
            "+wheel_invert",
            "+map_drag_invert",
            "+map_key_speed",
            "+menu_mouse",
            "+bindings_only",
            "+wheel_sensitivity",
            "+wheel_hold",
            "+map_drag_sensitivity",
            "+vehicle_auto_center",
            "+prompts",
            "+dualsense",
            "+ds_triggers",
            "+ds_trigger_strength",
            "+ds_haptics",
            "+generic_pads",
            "+hid_pads",
        ] {
            assert!(keys.contains(&key), "{key} not in the Controls tab");
            if let Some(start) = key.strip_prefix('+') {
                assert!(super::super::extra::start(start).is_some(), "{start} is no start option");
            }
        }
        assert!(controls.1.iter().any(|(title, _)| *title == BINDINGS));
    }

    #[test]
    fn key_bindings_list_every_control_with_a_label_in_every_language() {
        let mut tabs = vec![Tab { name: "look.tab.controls", sections: vec![Section { title: BINDINGS, items: Vec::new() }] }];
        fill_bindings(&mut tabs, mouse::Profile::Classic);
        let items = &tabs[0].sections[0].items;
        assert_eq!(items.len(), mouse::CONTROLS.len() + 2);
        assert_eq!(items[0], Item::Profile);
        assert_eq!(items[items.len() - 1], Item::ResetControls);
        assert!(items[1..items.len() - 1].iter().enumerate().all(|(i, item)| *item == Item::Bind(i)));
        for control in mouse::CONTROLS {
            let key = format!("look.bind.{}", control.key);
            assert!(darner_core::i18n::lookup(&key).is_some(), "{key} has no text");
        }
    }

    fn sample(ask_reset: bool) -> View {
        let row = |label: &str, control| Line::Row {
            label: label.into(),
            value: "b".into(),
            values: vec!["a".into(), "b".into()],
            control,
            dim: false,
            pending: true,
        };
        View {
            hover_tab: None,
            top: None,
            chinese: false,
            title: "DARNER SETTINGS".into(),
            tabs: (0..7).map(|i| format!("TAB NUMBER {i}")).collect(),
            tab: 5,
            lines: vec![Line::Heading("H".into()), row("one", Control::Choice), row("two", Control::Switch(true))],
            picked: 1,
            help_title: "T".into(),
            help_text: "some help text that wraps".into(),
            options: vec![("a".into(), true), ("b".into(), false)],
            choosing: None,
            notes: vec!["note\tplain".into()],
            foot_note: Some("pending".into()),
            pad: false,
            playstation: false,
            editing: false,
            ask_reset,
            see: 20,
            text: 1.0,
            words: Words {
                buttons: [('Y', "RESET ALL"), ('X', "RESET"), ('T', "TAB"), ('A', "SELECT"), ('B', "BACK")].map(|(k, w)| (w.to_owned(), k)),
                reset_title: "RESET?".into(),
                reset_text: "text".into(),
                yes: "YES".into(),
                no: "NO".into(),
            },
            tags: Vec::new(),
            quick: 0,
            search: None,
            live: None,
            waiting: None,
        }
    }

    #[test]
    fn paints() {
        for ask in [false, true] {
            let (w, h, px) = paint(&sample(ask), 1280, 720).expect("painted");
            assert_eq!(px.len(), (w * h) as usize);
            assert!(px.iter().any(|p| p[3] == 255));
        }
        // The ground is see-through (20 %), the text is not.
        let (_, _, px) = paint(&sample(false), 1280, 720).unwrap();
        assert!(px.iter().any(|p| p[3] == 204) && px.iter().any(|p| p[3] == 255));
    }

    /// A picture of the look in `DARNER_MENU_SHOT` (a .ppm file), to compare with Darner's.
    #[test]
    #[ignore = "writes a picture; run with DARNER_MENU_SHOT"]
    fn look_picture() {
        let Some(path) = std::env::var_os("DARNER_MENU_SHOT") else { return };
        let (w, h, px) = paint(&sample(false), 1920, 1080).unwrap();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(path, ppm).unwrap();
    }
}
