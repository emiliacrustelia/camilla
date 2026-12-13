//! CLI for spike S12 (01 §3.4, DEC-14 D10, 04 M12(b)).

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use meta_spike::{Approach, Format, Policy, verify};

const USAGE: &str = "usage:
  meta-spike detect <file>
  meta-spike strip [--replace] [--author] [--makernote] <in> <out>
  meta-spike verify <orig> <stripped>
  meta-spike run-all [fixtures-dir] [results-dir]
  meta-spike gen-base <dir>
  meta-spike gen-rawprofile <jpeg-with-exif> <png> <out.png>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read(p: &str) -> Result<Vec<u8>, String> {
    fs::read(p).map_err(|e| format!("{p}: {e}"))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let s = |e: meta_spike::Error| e.to_string();
    match args.first().map(String::as_str) {
        Some("detect") if args.len() == 2 => {
            let b = read(&args[1])?;
            let f = meta_spike::detect(&b).map_err(s)?;
            let o = meta_spike::orientation(&b).map_err(s)?;
            println!("orientation: {}", verify::orientation_str(&o));
            for x in &f {
                println!("{}\t{}\t{}", x.kind.as_str(), x.field, x.container);
            }
            if f.is_empty() {
                println!("no findings");
            }
            Ok(ExitCode::SUCCESS)
        }
        Some("strip") if args.len() >= 3 => {
            let mut approach = Approach::Scrub;
            let mut policy = Policy::default();
            let mut paths = Vec::new();
            for a in &args[1..] {
                match a.as_str() {
                    "--replace" => approach = Approach::Replace,
                    "--author" => policy.author = true,
                    "--makernote" => policy.makernote = true,
                    p => paths.push(p),
                }
            }
            let [input, output] = paths[..] else {
                return Err(USAGE.into());
            };
            let b = read(input)?;
            let out = meta_spike::strip(&b, approach, &policy).map_err(s)?;
            fs::write(output, &out).map_err(|e| format!("{output}: {e}"))?;
            println!(
                "{} -> {} ({} -> {} bytes, {})",
                input,
                output,
                b.len(),
                out.len(),
                if out == b { "unchanged" } else { "rewritten" }
            );
            Ok(ExitCode::SUCCESS)
        }
        Some("verify") if args.len() == 3 => verify_cmd(&args[1], &args[2]),
        Some("run-all") if args.len() <= 3 => {
            let fixtures = args.get(1).map_or("fixtures", String::as_str);
            let results = args.get(2).map_or("results", String::as_str);
            let all = meta_spike::report::run_all(
                Path::new(fixtures),
                Path::new(results),
                Path::new("out"),
            )
            .map_err(s)?;
            let mut failed = 0;
            for f in &all {
                for r in &f.strips {
                    println!(
                        "{:<18} {:<22} {}",
                        f.file,
                        r.approach,
                        if r.ok { "ok" } else { "NOT OK" }
                    );
                    if !r.ok && (r.approach == "a-scrub" || r.approach == "b-replace") {
                        failed += 1;
                    }
                }
            }
            println!("wrote {results}/s12-results.json and {results}/s12-results.md");
            Ok(if failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
        Some("gen-base") if args.len() == 2 => {
            meta_spike::fixture_gen::write_base(Path::new(&args[1])).map_err(|e| e.to_string())?;
            Ok(ExitCode::SUCCESS)
        }
        Some("gen-rawprofile") if args.len() == 4 => {
            meta_spike::fixture_gen::write_raw_profile_png(
                Path::new(&args[1]),
                Path::new(&args[2]),
                Path::new(&args[3]),
            )
            .map_err(s)?;
            Ok(ExitCode::SUCCESS)
        }
        _ => {
            eprintln!("{USAGE}");
            Ok(ExitCode::from(2))
        }
    }
}

fn verify_cmd(orig: &str, stripped: &str) -> Result<ExitCode, String> {
    let a = read(orig)?;
    let b = read(stripped)?;
    let fmt = Format::sniff(&a).ok_or("unknown format")?;
    let mut ok = true;
    let mut line = |name: &str, good: bool, detail: String| {
        ok &= good;
        println!("{:<5} {name}: {detail}", if good { "ok" } else { "FAIL" });
    };
    if fmt == Format::Heif {
        let scratch = Path::new("out/verify");
        let pa = verify::sips_rgba_sha256(Path::new(orig), scratch);
        let pb = verify::sips_rgba_sha256(Path::new(stripped), scratch);
        line(
            "pixels (sips decode)",
            pa.is_some() && pa == pb,
            format!("{pa:?} vs {pb:?}"),
        );
        let same = verify::heif_outside_metadata_identical(&a, &b).unwrap_or(false);
        line("bytes outside metadata items", same, same.to_string());
    } else {
        let pa = verify::rgba_sha256(&a, fmt).map_err(|e| e.to_string())?;
        let pb = verify::rgba_sha256(&b, fmt).map_err(|e| e.to_string())?;
        line("pixels (RGBA8 sha256)", pa == pb, format!("{pa} vs {pb}"));
    }
    let (what, ca) = verify::coded_sha256(&a, fmt).map_err(|e| e.to_string())?;
    let (_, cb) = verify::coded_sha256(&b, fmt).map_err(|e| e.to_string())?;
    line(what, ca == cb, format!("{ca} vs {cb}"));
    let oa = meta_spike::orientation(&a).map_err(|e| e.to_string())?;
    let ob = meta_spike::orientation(&b).map_err(|e| e.to_string())?;
    line(
        "orientation",
        oa == ob,
        format!(
            "{} -> {}",
            verify::orientation_str(&oa),
            verify::orientation_str(&ob)
        ),
    );
    let after = meta_spike::detect(&b).map_err(|e| e.to_string())?;
    let policy = Policy::default();
    let left: Vec<String> = after
        .iter()
        .filter(|f| policy.removes(f.kind))
        .map(|f| f.field.clone())
        .collect();
    line(
        "no sensitive findings left",
        left.is_empty(),
        format!("{left:?}"),
    );
    let can = verify::canaries_present(&b);
    line(
        "no fake values left in bytes",
        can.is_empty(),
        format!("{can:?}"),
    );
    match verify::exiftool(Path::new(stripped)) {
        Some(l) => {
            let t = verify::summarize(&l);
            line(
                "exiftool: no GPS/location/owner/serial",
                t.sensitive.is_empty(),
                format!("{:?}", t.sensitive),
            );
            println!("info  exiftool kept: {}", t.kept.join(", "));
        }
        None => println!("skip  exiftool not available"),
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
