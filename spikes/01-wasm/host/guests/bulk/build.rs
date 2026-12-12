//! Generates many distinct functions so the `bulk` component is roughly the
//! size render-core.wasm will be (S15). Std only.
use std::fmt::Write as _;

fn main() {
    let n: usize = std::env::var("BULK_FUNCS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    println!("cargo:rerun-if-env-changed=BULK_FUNCS");
    println!("cargo:rerun-if-changed=build.rs");
    let mut src = String::new();
    for i in 0..n {
        let sep = [',', ';', '|', '/', '-', '+', '#', '%'][i % 8];
        let c1 = 2654435761u64.wrapping_mul(i as u64 + 1) | 1;
        let c2 = (i as u64).wrapping_mul(40503) ^ 0x9e37;
        let take = 3 + i % 17;
        let asc = i % 2 == 0;
        let cmp = if asc { "a.1.cmp(b.1)" } else { "b.1.cmp(a.1)" };
        let _ = write!(
            src,
            r#"
#[inline(never)]
fn f{i}(s: &str) -> String {{
    let mut m: BTreeMap<String, u64> = BTreeMap::new();
    for (k, w) in s.split(|c: char| c == '{sep}' || c.is_whitespace()).enumerate() {{
        if w.is_empty() {{ continue; }}
        *m.entry(w.to_lowercase()).or_insert(0) += (k as u64).wrapping_mul({c1}) ^ {c2};
    }}
    let mut v: Vec<(&String, &u64)> = m.iter().collect();
    v.sort_by(|a, b| {cmp}.then_with(|| a.0.len().cmp(&(b.0.len() ^ {i}))).then(a.0.cmp(b.0)));
    let mut out = String::new();
    for (w, n) in v.iter().take({take}) {{
        let _ = write!(out, "<li data-f=\"{i}\" data-n=\"{{}}\">{{}}</li>", n, w.replace('<', "&lt;"));
    }}
    out
}}
"#
        );
    }
    src.push_str("\nfn dispatch(i: usize, s: &str) -> String {\n    match i % ");
    let _ = write!(src, "{n} {{\n");
    for i in 0..n {
        let _ = writeln!(src, "        {i} => f{i}(s),");
    }
    src.push_str("        _ => String::new(),\n    }\n}\n");
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap_or_default());
    if let Err(e) = std::fs::write(out.join("generated.rs"), src) {
        println!("cargo:warning=cannot write generated.rs: {e}");
        std::process::exit(1);
    }
}
