//! `run-all`: strips every fixture with every approach, verifies each
//! output, and writes `results/s12-results.json` and `.md` (S12).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::crates_eval::{self, CrateRead, CrateStrip};
use crate::verify::{self, Exiftool};
use crate::{Approach, Finding, Format, Policy, Result};

#[derive(Debug, Clone)]
pub struct StripResult {
    pub approach: String,
    pub error: Option<String>,
    pub size_after: usize,
    pub byte_identical: bool,
    pub pixels_method: String,
    pub pixels_equal: Option<bool>,
    pub coded_what: String,
    pub coded_equal: Option<bool>,
    pub outside_metadata_identical: Option<bool>,
    pub orientation_before: String,
    pub orientation_after: String,
    pub exiftool_orientation_after: Option<String>,
    pub exiftool_rotation_after: Option<String>,
    pub orientation_kept: bool,
    pub detected_after: Vec<Finding>,
    pub residual_sensitive: Vec<String>,
    pub residual_author: Vec<String>,
    pub canaries: Vec<&'static str>,
    pub kept: Vec<String>,
    pub lost: Vec<String>,
    pub icc_kept: Option<bool>,
    pub exiftool_warnings: Vec<String>,
    pub ok: bool,
}

#[derive(Debug, Clone)]
pub struct FixtureResult {
    pub file: String,
    pub format: Format,
    pub size: usize,
    pub containers: Vec<String>,
    pub detected: Vec<Finding>,
    pub orientation: String,
    pub exiftool: Option<Exiftool>,
    pub crate_reads: Vec<CrateRead>,
    pub strips: Vec<StripResult>,
}

fn containers(b: &[u8], fmt: Format) -> Vec<String> {
    match fmt {
        Format::Jpeg => crate::jpeg::segment_kinds(b),
        Format::Png => crate::png::chunk_kinds(b),
        Format::WebP => crate::webp::chunk_kinds(b),
        Format::Heif => crate::heif::item_kinds(b),
    }
    .unwrap_or_else(|e| vec![format!("error: {e}")])
}

fn pixels(b: &[u8], path: &Path, fmt: Format, scratch: &Path) -> (String, Option<String>) {
    match fmt {
        Format::Heif => (
            "sips -> PNG, RGBA8 sha256".into(),
            verify::sips_rgba_sha256(path, scratch),
        ),
        _ => (
            "image crate RGBA8 sha256".into(),
            verify::rgba_sha256(b, fmt).ok(),
        ),
    }
}

fn eq(a: &Option<String>, b: &Option<String>) -> Option<bool> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a == b),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn check(
    approach: &str,
    orig: &[u8],
    out: Result<Vec<u8>>,
    out_path: &Path,
    fmt: Format,
    before_pixels: &Option<String>,
    before_tool: &Option<Exiftool>,
    before_warnings: &[String],
    scratch: &Path,
    clean: bool,
) -> StripResult {
    let o_before = crate::orientation(orig).unwrap_or_default();
    let mut r = StripResult {
        approach: approach.to_string(),
        error: None,
        size_after: 0,
        byte_identical: false,
        pixels_method: String::new(),
        pixels_equal: None,
        coded_what: String::new(),
        coded_equal: None,
        outside_metadata_identical: None,
        orientation_before: verify::orientation_str(&o_before),
        orientation_after: String::new(),
        exiftool_orientation_after: None,
        exiftool_rotation_after: None,
        orientation_kept: false,
        detected_after: Vec::new(),
        residual_sensitive: Vec::new(),
        residual_author: Vec::new(),
        canaries: Vec::new(),
        kept: Vec::new(),
        lost: Vec::new(),
        icc_kept: None,
        exiftool_warnings: Vec::new(),
        ok: false,
    };
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            r.error = Some(e.to_string());
            return r;
        }
    };
    if let Some(dir) = out_path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Err(e) = fs::write(out_path, &out) {
        r.error = Some(format!("write: {e}"));
        return r;
    }
    r.size_after = out.len();
    r.byte_identical = out == orig;

    let (method, after_pixels) = pixels(&out, out_path, fmt, scratch);
    r.pixels_method = method;
    r.pixels_equal = eq(before_pixels, &after_pixels);
    match (
        verify::coded_sha256(orig, fmt),
        verify::coded_sha256(&out, fmt),
    ) {
        (Ok((what, a)), Ok((_, b))) => {
            r.coded_what = what.to_string();
            r.coded_equal = Some(a == b);
        }
        (_, Err(e)) | (Err(e), _) => r.coded_what = format!("error: {e}"),
    }
    if fmt == Format::Heif {
        r.outside_metadata_identical = verify::heif_outside_metadata_identical(orig, &out).ok();
    }
    let o_after = crate::orientation(&out).unwrap_or_default();
    r.orientation_after = verify::orientation_str(&o_after);
    r.detected_after = crate::detect(&out).unwrap_or_default();
    r.canaries = verify::canaries_present(&out);

    let after_tool = verify::exiftool(out_path).map(|l| verify::summarize(&l));
    if let Some(t) = &after_tool {
        r.residual_sensitive = t.sensitive.clone();
        r.residual_author = t.author.clone();
        r.kept = t.kept.clone();
        r.exiftool_orientation_after = t.orientation.clone();
        r.exiftool_rotation_after = t.heif_rotation.clone();
        if let Some(b) = before_tool {
            r.lost = b
                .kept
                .iter()
                .filter(|k| !t.kept.contains(k))
                .cloned()
                .collect();
            r.icc_kept = b
                .icc_description
                .as_ref()
                .map(|d| t.icc_description.as_ref() == Some(d));
        }
    }
    // Only warnings the original did not already have.
    r.exiftool_warnings = verify::exiftool_warnings(out_path)
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !before_warnings.contains(w))
        .collect();

    let tool_orientation_kept = match (before_tool, &after_tool) {
        (Some(b), Some(a)) => b.orientation == a.orientation && b.heif_rotation == a.heif_rotation,
        _ => true,
    };
    r.orientation_kept = o_before == o_after && tool_orientation_kept;
    let policy = Policy::default();
    r.ok = if clean {
        r.byte_identical
    } else {
        r.pixels_equal == Some(true)
            && r.coded_equal == Some(true)
            && r.orientation_kept
            && r.residual_sensitive.is_empty()
            && r.canaries.is_empty()
            && !r.detected_after.iter().any(|f| policy.removes(f.kind))
    };
    r
}

pub fn fixture_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| crate::Error(format!("{}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("jpg" | "png" | "webp" | "heic")
            )
        })
        .collect();
    v.sort();
    Ok(v)
}

pub fn run_fixture(path: &Path, out_dir: &Path, scratch: &Path) -> Result<FixtureResult> {
    let b = fs::read(path).map_err(|e| crate::Error(e.to_string()))?;
    let fmt = Format::sniff(&b).ok_or(crate::Error("unknown format".into()))?;
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    let clean = file.starts_with("clean");
    let detected = crate::detect(&b)?;
    let before_tool = verify::exiftool(path).map(|l| verify::summarize(&l));
    let (_, before_pixels) = pixels(&b, path, fmt, scratch);
    let before_warnings = verify::exiftool_warnings(path).unwrap_or_default();

    let mut strips = Vec::new();
    let policy = Policy::default();
    for a in [Approach::Scrub, Approach::Replace] {
        let out_path = out_dir.join(a.as_str()).join(&file);
        strips.push(check(
            a.as_str(),
            &b,
            crate::strip(&b, a, &policy),
            &out_path,
            fmt,
            &before_pixels,
            &before_tool,
            &before_warnings,
            scratch,
            clean,
        ));
    }
    for c in CrateStrip::ALL {
        let out_path = out_dir.join(c.as_str()).join(&file);
        strips.push(check(
            c.as_str(),
            &b,
            c.run(&b, fmt),
            &out_path,
            fmt,
            &before_pixels,
            &before_tool,
            &before_warnings,
            scratch,
            clean,
        ));
    }
    Ok(FixtureResult {
        file,
        format: fmt,
        size: b.len(),
        containers: containers(&b, fmt),
        orientation: verify::orientation_str(&crate::orientation(&b).unwrap_or_default()),
        detected,
        exiftool: before_tool,
        crate_reads: crates_eval::read_all(&b, fmt),
        strips,
    })
}

fn tool_version(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "not available".into())
}

/// Runs everything and writes the result files. Returns the fixture
/// results.
pub fn run_all(fixtures: &Path, results: &Path, scratch: &Path) -> Result<Vec<FixtureResult>> {
    let mut all = Vec::new();
    let stripped = scratch.join("stripped");
    for p in fixture_files(fixtures)? {
        all.push(run_fixture(&p, &stripped, &scratch.join("sips"))?);
    }
    fs::create_dir_all(results).map_err(|e| crate::Error(e.to_string()))?;
    let exiftool_v = tool_version("exiftool", &["-ver"]);
    let sips_v = if Command::new("sips").arg("--help").output().is_ok() {
        "available (macOS)".to_string()
    } else {
        "not available".to_string()
    };
    let w = |name: &str, s: String| {
        fs::write(results.join(name), s).map_err(|e| crate::Error(e.to_string()))
    };
    w("s12-results.json", to_json(&all, &exiftool_v, &sips_v))?;
    w("s12-results.md", to_md(&all, &exiftool_v, &sips_v))?;
    for a in [Approach::Scrub, Approach::Replace] {
        let mut s = String::new();
        for f in &all {
            let p = stripped.join(a.as_str()).join(&f.file);
            let _ = writeln!(s, "======== {}/{}", a.as_str(), f.file);
            for (g, t, v) in verify::exiftool(&p).unwrap_or_default() {
                let _ = writeln!(s, "[{g}] {t} : {v}");
            }
        }
        w(&format!("exiftool-after-{}.txt", a.as_str()), s)?;
    }
    Ok(all)
}

// ---------- JSON ----------

fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn jarr<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
    format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(", "))
}

fn jopt<T>(v: &Option<T>, f: impl Fn(&T) -> String) -> String {
    v.as_ref().map_or("null".into(), f)
}

fn jfinding(f: &Finding) -> String {
    format!(
        "{{\"kind\": {}, \"field\": {}, \"container\": {}}}",
        js(f.kind.as_str()),
        js(&f.field),
        js(&f.container)
    )
}

fn jbool(b: &Option<bool>) -> String {
    jopt(b, |x| x.to_string())
}

fn to_json(all: &[FixtureResult], exiftool_v: &str, sips_v: &str) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{{");
    let _ = writeln!(s, "  \"spike\": \"S12\",");
    let _ = writeln!(
        s,
        "  \"ids\": [\"DEC-14 D10\", \"01 §3.4\", \"04 T6.5\", \"04 M12(b)\"],"
    );
    let _ = writeln!(
        s,
        "  \"tools\": {{\"exiftool\": {}, \"sips\": {}}},",
        js(exiftool_v),
        js(sips_v)
    );
    let _ = writeln!(s, "  \"fixtures\": [");
    for (i, f) in all.iter().enumerate() {
        let _ = writeln!(s, "    {{");
        let _ = writeln!(s, "      \"file\": {},", js(&f.file));
        let _ = writeln!(s, "      \"format\": {},", js(f.format.as_str()));
        let _ = writeln!(s, "      \"size\": {},", f.size);
        let _ = writeln!(
            s,
            "      \"containers\": {},",
            jarr(&f.containers, |c| js(c))
        );
        let _ = writeln!(s, "      \"orientation\": {},", js(&f.orientation));
        let _ = writeln!(s, "      \"detected\": {},", jarr(&f.detected, jfinding));
        let _ = writeln!(
            s,
            "      \"exiftool_sensitive\": {},",
            jopt(&f.exiftool, |t| jarr(&t.sensitive, |x| js(x)))
        );
        let _ = writeln!(
            s,
            "      \"exiftool_author\": {},",
            jopt(&f.exiftool, |t| jarr(&t.author, |x| js(x)))
        );
        let _ = writeln!(
            s,
            "      \"crate_reads\": {},",
            jarr(&f.crate_reads, |c| format!(
                "{{\"crate\": {}, \"found\": {}, \"orientation\": {}, \"error\": {}}}",
                js(c.krate),
                jarr(&c.found, |x| js(x)),
                jopt(&c.orientation, |o| o.to_string()),
                jopt(&c.error, |e| js(e))
            ))
        );
        let _ = writeln!(s, "      \"strips\": [");
        for (k, r) in f.strips.iter().enumerate() {
            let fields = [
                ("approach", js(&r.approach)),
                ("ok", r.ok.to_string()),
                ("error", jopt(&r.error, |e| js(e))),
                ("size_before", f.size.to_string()),
                ("size_after", r.size_after.to_string()),
                ("byte_identical", r.byte_identical.to_string()),
                ("pixels_method", js(&r.pixels_method)),
                ("pixels_equal", jbool(&r.pixels_equal)),
                ("coded_what", js(&r.coded_what)),
                ("coded_equal", jbool(&r.coded_equal)),
                (
                    "outside_metadata_identical",
                    jbool(&r.outside_metadata_identical),
                ),
                ("orientation_before", js(&r.orientation_before)),
                ("orientation_after", js(&r.orientation_after)),
                (
                    "exiftool_orientation_after",
                    jopt(&r.exiftool_orientation_after, |x| js(x)),
                ),
                (
                    "exiftool_heif_rotation_after",
                    jopt(&r.exiftool_rotation_after, |x| js(x)),
                ),
                ("orientation_kept", r.orientation_kept.to_string()),
                ("detected_after", jarr(&r.detected_after, jfinding)),
                ("residual_sensitive", jarr(&r.residual_sensitive, |x| js(x))),
                ("residual_author", jarr(&r.residual_author, |x| js(x))),
                ("canaries_in_bytes", jarr(&r.canaries, |x| js(x))),
                ("icc_kept", jbool(&r.icc_kept)),
                ("lost_non_sensitive", jarr(&r.lost, |x| js(x))),
                ("exiftool_warnings", jarr(&r.exiftool_warnings, |x| js(x))),
            ];
            let body = fields
                .iter()
                .map(|(k, v)| format!("          {}: {}", js(k), v))
                .collect::<Vec<_>>()
                .join(",\n");
            let comma = if k + 1 < f.strips.len() { "," } else { "" };
            let _ = writeln!(s, "        {{\n{body}\n        }}{comma}");
        }
        let _ = writeln!(s, "      ]");
        let comma = if i + 1 < all.len() { "," } else { "" };
        let _ = writeln!(s, "    }}{comma}");
    }
    let _ = writeln!(s, "  ]");
    let _ = writeln!(s, "}}");
    s
}

// ---------- Markdown ----------

fn yn(b: Option<bool>) -> &'static str {
    match b {
        Some(true) => "yes",
        Some(false) => "**no**",
        None => "n/a",
    }
}

fn kinds(f: &[Finding]) -> String {
    let mut m: BTreeMap<&str, usize> = BTreeMap::new();
    for x in f {
        *m.entry(x.kind.as_str()).or_default() += 1;
    }
    if m.is_empty() {
        return "none".into();
    }
    m.iter()
        .map(|(k, n)| format!("{k} {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn list_or_none(v: &[String]) -> String {
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

fn to_md(all: &[FixtureResult], exiftool_v: &str, sips_v: &str) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# S12 results (generated by `cargo run -- run-all`)\n");
    let _ = writeln!(
        s,
        "Traces: DEC-14 D10, 01 §3.4, 04 T6.5, 04 M12(b). exiftool {exiftool_v}; sips {sips_v}.\n"
    );
    let _ = writeln!(
        s,
        "Pixel identity: JPEG, PNG and WebP decode through the `image` crate to RGBA8 and are hashed; HEIC is decoded by `sips` to PNG, then hashed the same way. \"Coded data\" compares the compressed image data itself: JPEG scans (first SOS to EOI), PNG IDAT, WebP VP8/VP8L/ALPH chunks, HEIC coded items with their properties (`hvcC`, `ispe`, `colr`, `irot`, `imir`). Residuals are what exiftool still reports as GPS, location, owner or serial fields. `ok` means: pixels and coded data equal, orientation unchanged (parser and exiftool), no residual sensitive field, none of the fake values left in the file bytes. For clean files, `ok` means byte-identical output.\n"
    );

    let _ = writeln!(s, "## Detection\n");
    let _ = writeln!(
        s,
        "| File | Size | Orientation | Detected (by class) | Fields |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|");
    for f in all {
        let fields: Vec<String> = f
            .detected
            .iter()
            .map(|d| format!("{} ({})", d.field, d.container))
            .collect();
        let _ = writeln!(
            s,
            "| {} | {} B | {} | {} | {} |",
            f.file,
            f.size,
            f.orientation,
            kinds(&f.detected),
            list_or_none(&fields)
        );
    }

    let _ = writeln!(s, "\n## Strip results\n");
    let _ = writeln!(
        s,
        "Approaches. **a-scrub**: remove only the sensitive EXIF entries, XMP properties and IPTC datasets; EXIF and XMP are edited in place at the same length. **b-replace**: drop the EXIF, XMP and IPTC containers and put back a minimal EXIF with Orientation only; for HEIC this is (c), the Exif and XMP item payloads overwritten in place with same-length minimal data. Both run only when detection finds something (clean files pass through). The crate approaches run unconditionally, so on clean files they show whether the crate rewrites a file it has no reason to touch: **l-little_exif** (little_exif removes the GPS, owner and serial EXIF tags and writes the file; EXIF only), **k-kamadak-rebuild** (kamadak-exif's experimental Writer re-serializes the TIFF without those tags; this spike's container code puts it back; EXIF only, not the PNG raw profile), **i-img-parts-replace** (approach b through img-parts; no HEIC).\n"
    );
    let _ = writeln!(
        s,
        "| File | Approach | ok | Pixels equal | Coded data equal | HEIC bytes outside metadata equal | Orientation after | Kept | Residual sensitive (exiftool) | Residual author | Size before → after | Error |"
    );
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|");
    for f in all {
        for r in &f.strips {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} → {} | {} |",
                f.file,
                r.approach,
                if r.ok { "yes" } else { "**no**" },
                yn(r.pixels_equal),
                yn(r.coded_equal),
                yn(r.outside_metadata_identical),
                r.orientation_after,
                if r.orientation_kept { "yes" } else { "**no**" },
                list_or_none(&r.residual_sensitive),
                list_or_none(&r.residual_author),
                f.size,
                r.size_after,
                r.error.clone().unwrap_or_default()
            );
        }
    }

    let _ = writeln!(s, "\n## Non-sensitive metadata lost per approach\n");
    let _ = writeln!(s, "| File | Approach | ICC kept | Lost fields (exiftool) |");
    let _ = writeln!(s, "|---|---|---|---|");
    for f in all.iter().filter(|f| !f.file.starts_with("clean")) {
        for r in f.strips.iter().filter(|r| r.error.is_none()) {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} |",
                f.file,
                r.approach,
                yn(r.icc_kept),
                list_or_none(&r.lost)
            );
        }
    }

    let _ = writeln!(s, "\n## New exiftool warnings on the outputs\n");
    let _ = writeln!(
        s,
        "`exiftool -validate -warning -error`, minus the warnings the original already had.\n"
    );
    let mut any = false;
    for f in all {
        for r in &f.strips {
            if !r.exiftool_warnings.is_empty() {
                any = true;
                let _ = writeln!(
                    s,
                    "- {} / {}: {}",
                    f.file,
                    r.approach,
                    r.exiftool_warnings.join("; ")
                );
            }
        }
    }
    if !any {
        let _ = writeln!(s, "None.");
    }

    let _ = writeln!(s, "\n## What the candidate crates read\n");
    let _ = writeln!(
        s,
        "EXIF only: GPS tag count, CameraOwnerName, BodySerialNumber, LensSerialNumber, and Orientation. None of the crates reads XMP or IPTC location.\n"
    );
    let _ = writeln!(s, "| File | Crate | Found | Orientation | Error |");
    let _ = writeln!(s, "|---|---|---|---|---|");
    for f in all {
        for c in &f.crate_reads {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} |",
                f.file,
                c.krate,
                list_or_none(&c.found),
                c.orientation.map_or("-".into(), |o| o.to_string()),
                c.error.clone().unwrap_or_default()
            );
        }
    }

    let _ = writeln!(s, "\n## Containers\n");
    for f in all {
        let _ = writeln!(s, "- {}: {}", f.file, f.containers.join("; "));
    }
    s
}
