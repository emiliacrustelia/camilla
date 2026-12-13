//! The per-user data folder (01 §2.2, §5.3; D5; phase 05 task 3.4): every
//! platform branch and the `SITE_EDITOR_DATA_DIR` override, through an
//! injected environment so the real one is never read or changed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use store::{DataDirError, DataLayout, Platform, data_dir_from};

/// An environment made of `vars`.
fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
    let map: BTreeMap<String, OsString> = vars
        .iter()
        .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
        .collect();
    move |name| map.get(name).cloned()
}

fn cwd() -> io::Result<PathBuf> {
    Ok(PathBuf::from("/work/dir"))
}

/// For cases that must not read the current folder: reading it fails the
/// lookup, and so the test.
fn no_cwd() -> io::Result<PathBuf> {
    Err(io::Error::other("the current folder must not be read here"))
}

const ALL: [Platform; 3] = [Platform::MacOs, Platform::Windows, Platform::OtherUnix];

#[test]
fn d5_override_wins_on_every_platform() {
    let tmp = tempfile::tempdir().unwrap();
    let abs = tmp.path().to_str().unwrap();
    for platform in ALL {
        let vars = env(&[
            ("SITE_EDITOR_DATA_DIR", abs),
            ("HOME", "/home/u"),
            ("XDG_DATA_HOME", "/xdg"),
            ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
        ]);
        assert_eq!(data_dir_from(platform, vars, no_cwd).unwrap(), tmp.path());
    }
}

#[test]
fn d5_relative_override_is_resolved_against_the_current_folder() {
    for platform in ALL {
        let vars = env(&[("SITE_EDITOR_DATA_DIR", "dev-data"), ("HOME", "/home/u")]);
        assert_eq!(
            data_dir_from(platform, vars, cwd).unwrap(),
            Path::new("/work/dir").join("dev-data")
        );
    }
}

#[test]
fn d5_relative_override_without_a_current_folder_is_an_error() {
    let vars = env(&[("SITE_EDITOR_DATA_DIR", "dev-data")]);
    let gone = || Err(io::Error::from(io::ErrorKind::NotFound));
    assert!(matches!(
        data_dir_from(Platform::OtherUnix, vars, gone),
        Err(DataDirError::CurrentDir(_))
    ));
}

#[test]
fn d5_empty_override_is_ignored() {
    let vars = env(&[("SITE_EDITOR_DATA_DIR", ""), ("HOME", "/home/u")]);
    assert_eq!(
        data_dir_from(Platform::OtherUnix, vars, no_cwd).unwrap(),
        Path::new("/home/u").join(".local/share/site-editor")
    );
}

#[test]
fn d5_macos_application_support() {
    let vars = env(&[("HOME", "/Users/u"), ("XDG_DATA_HOME", "/xdg")]);
    assert_eq!(
        data_dir_from(Platform::MacOs, vars, no_cwd).unwrap(),
        Path::new("/Users/u")
            .join("Library")
            .join("Application Support")
            .join("site-editor")
    );
    assert!(matches!(
        data_dir_from(Platform::MacOs, env(&[]), no_cwd),
        Err(DataDirError::NoHome)
    ));
}

#[test]
fn d5_linux_xdg_data_home_when_absolute() {
    let vars = env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "/data/xdg")]);
    assert_eq!(
        data_dir_from(Platform::OtherUnix, vars, no_cwd).unwrap(),
        Path::new("/data/xdg").join("site-editor")
    );
}

#[test]
fn d5_linux_relative_or_empty_xdg_data_home_falls_back_to_home() {
    for xdg in ["relative/xdg", ""] {
        let vars = env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", xdg)]);
        assert_eq!(
            data_dir_from(Platform::OtherUnix, vars, no_cwd).unwrap(),
            Path::new("/home/u")
                .join(".local")
                .join("share")
                .join("site-editor"),
            "XDG_DATA_HOME={xdg:?}"
        );
    }
    assert!(matches!(
        data_dir_from(Platform::OtherUnix, env(&[("HOME", "")]), no_cwd),
        Err(DataDirError::NoHome)
    ));
}

#[test]
fn d5_windows_local_app_data_never_roaming() {
    let vars = env(&[
        ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
        ("APPDATA", r"C:\Users\u\AppData\Roaming"),
        ("HOME", "/home/u"),
    ]);
    assert_eq!(
        data_dir_from(Platform::Windows, vars, no_cwd).unwrap(),
        Path::new(r"C:\Users\u\AppData\Local").join("site-editor")
    );
    let roaming_only = env(&[("APPDATA", r"C:\Users\u\AppData\Roaming")]);
    assert!(matches!(
        data_dir_from(Platform::Windows, roaming_only, no_cwd),
        Err(DataDirError::NoLocalAppData)
    ));
}

#[test]
fn d5_current_platform_matches_the_build() {
    let expected = if cfg!(target_os = "macos") {
        Platform::MacOs
    } else if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::OtherUnix
    };
    assert_eq!(Platform::current(), expected);
}

#[test]
fn d5_layout_paths() {
    let layout = DataLayout::new("/data");
    let root = Path::new("/data");
    assert_eq!(layout.root(), root);
    assert_eq!(layout.workspace(), root.join("workspace"));
    assert_eq!(layout.tmp(), root.join("tmp"));
    assert_eq!(layout.git(), root.join("git"));
    assert_eq!(layout.run(), root.join("run"));
}
