//! The folders `darner get-dlss` and `darner get-fsr` fill, from Darner's start (`play.rs`):
//! NVIDIA's DLSS, frame generation and Streamline files in
//! `<home>\nvidia-sdk\Streamline\bin\x64`, AMD's FidelityFX files in `<home>\amd-fidelityfx`
//! (`<home>`: `DARNER_HOME`, else `%LOCALAPPDATA%\darner`; `darner_core::folders::home`).
//!
//! A folder counts only once a fetch finished there: every file of it is in it
//! ([`fetched_nvidia`], [`fetched_amd`]). A fetch that stopped part way (the connection lost,
//! or a file that failed its signature or hash check and was removed) leaves less, and such a
//! folder is neither used nor taken as done, so the next start offers the fetch again.
//!
//! The lookups that take these folders: the DLSS model folder ([`crate::dlss::model_folder`]),
//! Streamline's folder ([`crate::slfg::dir`]) and AMD's runtime ([`crate::ffx`]). A folder the
//! player names (`DARNER_DLSS_PATH`, `DARNER_STREAMLINE_DIR`, `DARNER_FSR_PATH`) always comes first.

use std::path::{Path, PathBuf};

/// What `get-nvidia-sdks.ps1` fetches (its `$dlls`): Streamline's interposer and plugins,
/// DLSS and DLSS frame generation.
pub const NVIDIA_FILES: [&str; 8] = [
    "sl.interposer.dll",
    "sl.common.dll",
    "sl.dlss.dll",
    "sl.dlss_g.dll",
    "sl.reflex.dll",
    "sl.pcl.dll",
    "nvngx_dlss.dll",
    "nvngx_dlssg.dll",
];

/// DLSS's model, which NGX looks for in the model folder.
pub const DLSS_MODEL: &str = "nvngx_dlss.dll";
/// DLSS frame generation's model.
pub const DLSSG_MODEL: &str = "nvngx_dlssg.dll";
/// DLSS Ray Reconstruction's model: without it in the model folder NGX takes the driver's
/// own copy, often an older one.
pub const DLSSD_MODEL: &str = "nvngx_dlssd.dll";

/// What `get-amd-fsr.ps1` fetches: AMD's loader and the two effect libraries it loads from its
/// own folder.
pub const AMD_FILES: [&str; 3] = [
    AMD_LOADER,
    "amd_fidelityfx_upscaler_dx12.dll",
    "amd_fidelityfx_framegeneration_dx12.dll",
];

/// AMD's loader, the file [`crate::ffx`] loads.
pub const AMD_LOADER: &str = "amd_fidelityfx_loader_dx12.dll";

/// Where `darner get-dlss` puts NVIDIA's files, under `home` (the script's `-To`).
pub fn nvidia_home_in(home: &Path) -> PathBuf {
    home.join("nvidia-sdk")
}

/// The folder of NVIDIA's DLLs in a fetch's folder `to` (`Streamline\bin\x64`, as the SDK has it).
pub fn nvidia_bin(to: &Path) -> PathBuf {
    to.join("Streamline").join("bin").join("x64")
}

/// Where `darner get-fsr` puts AMD's files, under `home` (the script's `-To`).
pub fn amd_home_in(home: &Path) -> PathBuf {
    home.join("amd-fidelityfx")
}

/// Whether a fetch of NVIDIA's files into the DLL folder `bin` finished: every file is there.
pub fn fetched_nvidia(bin: &Path) -> bool {
    NVIDIA_FILES.iter().all(|f| bin.join(f).is_file())
}

/// Whether a fetch of AMD's files into `dir` finished: every file is there.
pub fn fetched_amd(dir: &Path) -> bool {
    AMD_FILES.iter().all(|f| dir.join(f).is_file())
}

/// The fetched folder of NVIDIA's DLLs under `home`, where a fetch finished there.
pub fn nvidia_in(home: &Path) -> Option<PathBuf> {
    Some(nvidia_bin(&nvidia_home_in(home))).filter(|d| fetched_nvidia(d))
}

/// The fetched folder of AMD's DLLs under `home`, where a fetch finished there.
pub fn amd_in(home: &Path) -> Option<PathBuf> {
    Some(amd_home_in(home)).filter(|d| fetched_amd(d))
}

/// [`nvidia_in`] of the Darner folder in use.
pub fn nvidia() -> Option<PathBuf> {
    darner_core::folders::home().and_then(|h| nvidia_in(&h))
}

/// [`amd_in`] of the Darner folder in use.
pub fn amd() -> Option<PathBuf> {
    darner_core::folders::home().and_then(|h| amd_in(&h))
}

/// The folder beside `darner.exe` called `name`.
pub(crate) fn beside_exe(name: &str) -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(name)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A new empty folder for one test.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("darner-fetched-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub(crate) fn put(dir: &Path, files: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
    }

    #[test]
    fn a_fetch_counts_only_with_every_file_there() {
        let home = scratch("complete");
        assert_eq!(nvidia_in(&home), None);
        assert_eq!(amd_in(&home), None);
        let bin = nvidia_bin(&nvidia_home_in(&home));
        assert!(bin.ends_with(r"nvidia-sdk\Streamline\bin\x64") || bin.ends_with("nvidia-sdk/Streamline/bin/x64"));
        // The interposer alone (a fetch that stopped part way) is not a fetch.
        put(&bin, &["sl.interposer.dll"]);
        assert!(!fetched_nvidia(&bin));
        assert_eq!(nvidia_in(&home), None);
        put(&bin, &NVIDIA_FILES[..7]);
        assert!(!fetched_nvidia(&bin), "nvngx_dlssg.dll is missing");
        put(&bin, &NVIDIA_FILES);
        assert_eq!(nvidia_in(&home), Some(bin));
        let amd = amd_home_in(&home);
        put(&amd, &[AMD_LOADER]);
        assert_eq!(amd_in(&home), None, "the loader alone is not a fetch");
        put(&amd, &AMD_FILES);
        assert_eq!(amd_in(&home), Some(amd));
        let _ = std::fs::remove_dir_all(&home);
    }
}
