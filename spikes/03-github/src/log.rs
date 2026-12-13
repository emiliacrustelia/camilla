//! One log for the whole spike: every line is redacted, then printed and
//! appended to `out/log.md` (04 M2). Nothing else writes to stdout.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use crate::redact;

pub fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("out");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Redacts and writes one entry.
pub fn line(msg: &str) {
    let safe = redact::text(msg);
    println!("{safe}");
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(out_dir().join("log.md"))
    {
        let _ = writeln!(f, "{safe}");
    }
}

/// Starts a section for one command run.
pub fn section(title: &str) {
    line(&format!("\n## {title}\n"));
}
