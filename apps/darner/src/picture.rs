//! Darner's F1 Picture and Screen effects rows at the start: the switches
//! each row's saved value sets where the environment leaves them
//! ([`menu_choices`]), the title patches of the screen effects
//! ([`title_patches`]) and the aspect ratio's output size ([`with_aspect`]).

/// The variable a saved row sets, and the value, for the row's saved value
/// `saved` (none: never changed, the row's default). `None`: the variable
/// is left as it is.
fn switch_of(key: &str, saved: Option<&str>) -> Option<(&'static str, String)> {
    let saved = saved.map(str::trim);
    // The effect left out unless the row shows it (`1`): Darner's play defaults.
    if let Some(&(_, var)) = EFFECTS.iter().find(|(k, _)| *k == key) {
        return (saved != Some("1")).then(|| (var, "1".to_owned()));
    }
    match key {
        "aspect_ratio" => {
            let v = saved.filter(|v| ASPECTS.iter().any(|(a, _)| a == v))?;
            Some(("DARNER_ASPECT", v.to_owned()))
        }
        "adapter" => {
            let n = saved?.strip_prefix('#')?.parse::<usize>().ok()?;
            let card = darner_gpu::adapter::cards().get(n.checked_sub(1)?)?;
            Some(("DARNER_ADAPTER", card.clone()))
        }
        "sharpener" => saved.filter(|v| matches!(*v, "cas" | "rcas")).map(|v| ("DARNER_SHARPENER", v.to_owned())),
        "mip_bias" => {
            let v = saved.filter(|v| !v.is_empty() && darner_gpu::mip_bias::parse(v) != darner_gpu::mip_bias::Mode::Off)?;
            Some(("DARNER_MIP_BIAS", v.to_owned()))
        }
        "weather" => (saved == Some("classic")).then(|| ("DARNER_WEATHER", "classic".to_owned())),
        // Shown unless the row is off (`0`): the title's own heat haze by default.
        "heat_haze" => (saved == Some("0")).then(|| ("DARNER_NO_HEAT_HAZE", "1".to_owned())),
        // DLSS Ray Reconstruction, asked only when its row is on (`1`).
        "ray_reconstruction" => (saved == Some("1")).then(|| ("DARNER_RR", "1".to_owned())),
        // Its preset: NGX's own choice unless D or E is picked.
        "rr_preset" => saved.filter(|v| matches!(*v, "d" | "e")).map(|v| ("DARNER_RR_PRESET", v.to_ascii_uppercase())),
        _ => None,
    }
}

/// The screen effects rows and the `DARNER_NO_...` switch of each.
const EFFECTS: [(&str, &str); 6] = [
    ("vignette", "DARNER_NO_VIGNETTE"),
    ("aim_vignette", "DARNER_NO_AIM_VIGNETTE"),
    ("screen_gradient", "DARNER_NO_SCREEN_GRADIENT"),
    ("screen_overlay", "DARNER_NO_SCREEN_OVERLAY"),
    ("lens_flare", "DARNER_NO_LENS_FLARE"),
    ("depth_of_field", "DARNER_NO_DOF"),
];

/// The rows [`menu_choices`] reads.
const ROWS: [&str; 14] = [
    "aspect_ratio",
    "adapter",
    "sharpener",
    "mip_bias",
    "vignette",
    "aim_vignette",
    "screen_gradient",
    "screen_overlay",
    "lens_flare",
    "depth_of_field",
    "heat_haze",
    "weather",
    "ray_reconstruction",
    "rr_preset",
];

/// Each row's switch from the menu's file (`value`: a key's saved value),
/// where the environment does not set it. Before the title starts.
pub fn menu_choices(value: &dyn Fn(&str) -> Option<String>) {
    for key in ROWS {
        let Some((var, to)) = switch_of(key, value(key).as_deref()) else { continue };
        if std::env::var_os(var).is_some() {
            continue;
        }
        // SAFETY: at the start, before any thread of ours reads the environment.
        unsafe { std::env::set_var(var, &to) };
        darner_hle::settings::set_by_menu(var);
        println!("settings       menu: {var}={to}");
    }
}

/// Darner's ASPECT RATIO values and the output each gives at 1440 lines
/// (`native_1440p.rs` `for_aspect`).
const ASPECTS: [(&str, (u32, u32)); 4] = [("16:10", (2304, 1440)), ("21:9", (3440, 1440)), ("32:9", (5120, 1440)), ("4:3", (1920, 1440))];

/// The output size asked (`res`), with F1's aspect ratio (`DARNER_ASPECT`)
/// on it: as in Darner, a Series X row, and only for the 2560x1440 picture.
pub fn with_aspect(res: (u32, u32), series_s: bool) -> (u32, u32) {
    aspect_output(res, series_s, std::env::var("DARNER_ASPECT").ok().as_deref())
}

fn aspect_output(res: (u32, u32), series_s: bool, aspect: Option<&str>) -> (u32, u32) {
    if series_s || res != (2560, 1440) {
        return res;
    }
    let Some(&(_, size)) = aspect.and_then(|a| ASPECTS.iter().find(|(name, _)| *name == a.trim())) else {
        return res;
    };
    println!("resolution     aspect ratio {}: {}x{} (DARNER_ASPECT)", aspect.unwrap_or_default().trim(), size.0, size.1);
    size
}

/// Whether an output of `res` goes through the native output profile
/// (`crate::hooks::ultrawide_output`): the wide ones, and the other shapes
/// at 1440 lines F1's aspect ratio gives.
pub fn native_profile(res: (u32, u32)) -> bool {
    matches!(res, (3440, 1440) | (5120, 1440) | (2304, 1440) | (1920, 1440))
}

/// The screen effects that patch the title (`DARNER_NO_AIM_VIGNETTE=1`,
/// `DARNER_NO_LENS_FLARE=1`, `DARNER_WEATHER=classic`), on the image of
/// `size` bytes at `base`. Its bytes are compared first: another build is
/// left alone.
///
/// # Safety
/// The image stays mapped, and nothing of it has run yet.
#[cfg(windows)]
pub unsafe fn title_patches(base: usize, size: usize) {
    use darner_loader::title_patch::{Patched, apply_aim_vignette, apply_lens_flare};
    let say = |name: &str, what: &str, done: Patched| match done {
        Patched::Done => println!("title patch    {what} ({name})"),
        Patched::Differs => println!("title patch    {name} left out: the title's bytes are not the ones expected (another build?)"),
        Patched::Failed(why) => println!("title patch    {name} left out: {why}"),
    };
    type Apply = unsafe fn(usize, usize) -> Patched;
    let asked: [(&str, &str, Apply); 2] = [
        ("DARNER_NO_AIM_VIGNETTE", "no vignette when aiming or moving fast", apply_aim_vignette),
        ("DARNER_NO_LENS_FLARE", "no lens flare", apply_lens_flare),
    ];
    for (name, what, apply) in asked {
        if std::env::var(name).as_deref() == Ok("1") {
            // SAFETY: the caller's.
            say(&format!("{name}=1"), what, unsafe { apply(base, size) });
        }
    }
    match darner_loader::weather::asked() {
        Ok(false) => {}
        Err(other) => println!("title patch    DARNER_WEATHER={other} is not known (off, classic): weather left as the title has it"),
        // SAFETY: the caller's.
        Ok(true) => say(
            "DARNER_WEATHER=classic",
            "the weather walks every weather type, not the stuck cycle; seasons and story chapters not followed",
            unsafe { darner_loader::weather::apply_classic(base, size) },
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_effects_are_left_out_unless_shown() {
        for (key, var) in EFFECTS {
            assert_eq!(switch_of(key, None), Some((var, "1".to_owned())), "{key}");
            assert_eq!(switch_of(key, Some("0")), Some((var, "1".to_owned())), "{key}");
            assert_eq!(switch_of(key, Some("1")), None, "{key}");
        }
        assert_eq!(switch_of("weather", None), None);
        assert_eq!(switch_of("weather", Some("classic")), Some(("DARNER_WEATHER", "classic".to_owned())));
    }

    /// Ray Reconstruction is asked only when its row is on.
    #[test]
    fn ray_reconstruction_is_asked_only_when_its_row_is_on() {
        assert_eq!(switch_of("ray_reconstruction", None), None);
        assert_eq!(switch_of("ray_reconstruction", Some("0")), None);
        assert_eq!(switch_of("ray_reconstruction", Some("1")), Some(("DARNER_RR", "1".to_owned())));
        assert!(ROWS.contains(&"ray_reconstruction"));
        assert_eq!(switch_of("rr_preset", None), None);
        assert_eq!(switch_of("rr_preset", Some("")), None);
        assert_eq!(switch_of("rr_preset", Some("e")), Some(("DARNER_RR_PRESET", "E".to_owned())));
        assert_eq!(switch_of("rr_preset", Some("x")), None);
        assert!(ROWS.contains(&"rr_preset"));
    }

    /// The heat haze stays unless its row is off.
    #[test]
    fn the_heat_haze_is_left_out_only_when_its_row_is_off() {
        assert_eq!(switch_of("heat_haze", None), None);
        assert_eq!(switch_of("heat_haze", Some("1")), None);
        assert_eq!(switch_of("heat_haze", Some("0")), Some(("DARNER_NO_HEAT_HAZE", "1".to_owned())));
        assert!(ROWS.contains(&"heat_haze"));
    }

    #[test]
    fn the_other_rows_set_their_switch_only_off_their_default() {
        assert_eq!(switch_of("aspect_ratio", None), None);
        assert_eq!(switch_of("aspect_ratio", Some("16:9")), None);
        assert_eq!(switch_of("aspect_ratio", Some("21:9")), Some(("DARNER_ASPECT", "21:9".to_owned())));
        assert_eq!(switch_of("sharpener", Some("nis")), None);
        assert_eq!(switch_of("sharpener", Some("cas")), Some(("DARNER_SHARPENER", "cas".to_owned())));
        assert_eq!(switch_of("sharpener", Some("rcas")), Some(("DARNER_SHARPENER", "rcas".to_owned())));
        assert_eq!(switch_of("sharpener", None), None);
        assert_eq!(switch_of("mip_bias", None), None);
        assert_eq!(switch_of("mip_bias", Some("nonsense")), None);
        assert_eq!(switch_of("mip_bias", Some("-1.5")), Some(("DARNER_MIP_BIAS", "-1.5".to_owned())));
        assert_eq!(switch_of("adapter", Some("")), None);
        assert_eq!(switch_of("adapter", Some("#0")), None);
        assert_eq!(switch_of("hw_rt_host", Some("legacy")), None);
    }

    #[test]
    fn the_aspect_ratio_shapes_only_the_series_x_1440_picture() {
        assert_eq!(aspect_output((2560, 1440), false, Some("21:9")), (3440, 1440));
        assert_eq!(aspect_output((2560, 1440), false, Some(" 4:3 ")), (1920, 1440));
        assert_eq!(aspect_output((2560, 1440), false, Some("16:10")), (2304, 1440));
        assert_eq!(aspect_output((2560, 1440), false, Some("32:9")), (5120, 1440));
        assert_eq!(aspect_output((2560, 1440), false, None), (2560, 1440));
        assert_eq!(aspect_output((2560, 1440), false, Some("5:4")), (2560, 1440));
        assert_eq!(aspect_output((2560, 1440), true, Some("21:9")), (2560, 1440));
        assert_eq!(aspect_output((3840, 2160), false, Some("21:9")), (3840, 2160));
        for (_, size) in ASPECTS {
            assert!(native_profile(size));
        }
        assert!(!native_profile((2560, 1440)));
    }
}
