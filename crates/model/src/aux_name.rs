//! Aux file names (01 §2.6; 04 M8, T4.3).
//!
//! A module's `render` may return non-HTML files for its own output
//! folder (`feed.xml`). A name is one [`SafePath`] segment ending in `.xml`,
//! `.json` or `.txt`, and never a name the host writes itself.

use crate::path::{PathError, SafePath, fold};

/// The extensions an aux file may have (lowercase, as written).
pub const AUX_EXTENSIONS: [&str; 3] = [".xml", ".json", ".txt"];

/// Names the host writes into an output folder (05 B26), compared after
/// case folding, since output folders can live on case-insensitive disks.
pub const RESERVED_OUTPUT_NAMES: [&str; 3] = ["index.html", "index.json", "fragments.json"];

/// Why a name can't be an aux file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AuxNameError {
    /// Not a safe path (04 M8).
    #[error(transparent)]
    Path(#[from] PathError),
    /// More than one path segment.
    #[error("{0:?} has a folder; an aux file name is one segment")]
    NotOneSegment(String),
    /// Not `.xml`, `.json` or `.txt`, or only the extension.
    #[error("{0:?} must be a name ending in .xml, .json or .txt")]
    Extension(String),
    /// A name the host writes.
    #[error("{0:?} is reserved for the host")]
    Reserved(String),
}

/// Checks an aux file name (01 §2.6, 04 M8).
pub fn check_aux_name(name: &str) -> Result<SafePath, AuxNameError> {
    let path = SafePath::parse(name)?;
    if name.contains('/') {
        return Err(AuxNameError::NotOneSegment(name.to_owned()));
    }
    let folded = fold(name);
    if RESERVED_OUTPUT_NAMES.iter().any(|r| fold(r) == folded) {
        return Err(AuxNameError::Reserved(name.to_owned()));
    }
    let ext_ok = AUX_EXTENSIONS
        .iter()
        .any(|ext| name.len() > ext.len() && name.ends_with(ext));
    if !ext_ok {
        return Err(AuxNameError::Extension(name.to_owned()));
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 04 M8, T4.3: the aux-name corpus.
    #[test]
    fn m8_aux_names() {
        for ok in ["feed.xml", "data.json", "robots.txt", "a.b.json"] {
            assert!(check_aux_name(ok).is_ok(), "{ok}");
        }
        for (bad, why) in [
            ("../../.github/x.yml", "path"),
            ("sub/feed.xml", "segment"),
            ("/feed.xml", "path"),
            ("feed.html", "ext"),
            ("feed.svg", "ext"),
            ("feed.js", "ext"),
            ("feed.XML", "ext"),
            (".json", "ext"),
            ("index.json", "reserved"),
            ("INDEX.JSON", "reserved"),
            ("fragments.json", "reserved"),
            ("a:b.json", "path"),
            ("", "path"),
        ] {
            let e = check_aux_name(bad).unwrap_err();
            let got = match e {
                AuxNameError::Path(_) => "path",
                AuxNameError::NotOneSegment(_) => "segment",
                AuxNameError::Extension(_) => "ext",
                AuxNameError::Reserved(_) => "reserved",
            };
            assert_eq!(got, why, "{bad}");
        }
    }
}
