//! S14 Hayagriva spike: spec §7.4 references -> APA 7 and Chicago notes-bibliography,
//! citation clusters for adjacent APA groups (§7.3, cases v40–v43) and Chicago b-numbers
//! (N-CITE, v32). Throwaway; see planning/spikes/S14-hayagriva-csl.md.
//!
//! cargo run --release --locked -p s14-bench

#[path = "../../comp/src/core.rs"]
mod core;

use core::{parse_refs, render};

/// The `references` part shared by cases v40–v43 (verbatim from the cases).
const REFS: &str = r#"
[smith2020]
type = "book"
title = "Margins and Meaning"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}

[doe2021]
type = "article-journal"
title = "Notes on Notes"
author = [{family = "Doe", given = "John"}]
issued = {date-parts = [[2021]]}

[essay2025]
type = "webpage"
title = "Thinking in the Margin"
author = [{family = "Rivera", given = "Ana"}]
issued = {date-parts = [[2025]]}
"#;

/// Extra item for the APA same-author collapsing check (not in any case).
const EXTRA: &str = r#"
[smith2021]
type = "book"
title = "More Margins"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2021]]}
"#;

fn show(title: &str, style: &str, refs: &str, clusters: &[Vec<(&str, &str)>], notes: bool) -> String {
    let items = parse_refs(refs).expect("refs");
    let out = render(style, &items, clusters, notes).expect("render");
    let mut s = format!("## {title} [{style}]\n");
    for (cl, c) in clusters.iter().zip(&out.clusters) {
        s.push_str(&format!("cluster {cl:?}\n  html:    {}\n  members: {:?}\n  glue:    {:?}\n", c.html, c.members, c.glue));
    }
    s.push_str("bibliography:\n");
    for (k, b) in &out.bibliography {
        s.push_str(&format!("  {k}: {b}\n"));
    }
    s
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("timing") {
        let t = std::time::Instant::now();
        let n = hayagriva::archive::locales().len();
        let a = t.elapsed();
        let t = std::time::Instant::now();
        let _ = core::style("apa");
        let b = t.elapsed();
        let t = std::time::Instant::now();
        let _ = core::style("chicago-notes");
        let c = t.elapsed();
        let items = parse_refs(REFS).expect("refs");
        let t = std::time::Instant::now();
        let _ = render("apa", &items, &[vec![("smith2020", ""), ("doe2021", "p. 4")]], false);
        let d = t.elapsed();
        println!("locales() [{n} locales]: {a:?}; style(apa): {b:?}; style(chicago-notes): {c:?}; render(v40, apa) total: {d:?}");
        return;
    }
    let mut log = String::new();
    // Mapping (§7.4).
    let items = parse_refs(REFS).expect("refs");
    log.push_str(&format!("## mapping\n{} items; smith2020 = {:?}\n", items.len(),
        items.iter().find(|i| i.id().as_deref() == Some("smith2020"))));
    for bad in ["[x]\ntitle = \"no type\"\n", "[x]\ntype = \"book\"\nissued = 2.5\n", "x = 1\n", "[x\n"] {
        log.push_str(&format!("invalid {bad:?} -> {:?}\n", parse_refs(bad).err()));
    }
    // v34: one APA citation with a locator.
    log.push_str(&show("v34 single", "apa", REFS, &[vec![("smith2020", "p. 45")]], false));
    // v40: group [smith2020, doe2021 p. 4]; then essay2025 alone.
    log.push_str(&show("v40 group + single", "apa", REFS,
        &[vec![("smith2020", ""), ("doe2021", "p. 4")], vec![("essay2025", "")]], false));
    // v42: smith alone (x4 contexts), then group [doe2021, essay2025].
    log.push_str(&show("v42 fragment group", "apa", REFS,
        &[vec![("smith2020", "")], vec![("doe2021", ""), ("essay2025", "")]], false));
    // v43: group of three in body order smith, doe, essay.
    log.push_str(&show("v43 group of three", "apa", REFS,
        &[vec![("smith2020", ""), ("doe2021", ""), ("essay2025", "")]], false));
    // §7.3: APA 7 collapses repeated authors ("Smith, 2020, 2021").
    let both = format!("{REFS}{EXTRA}");
    log.push_str(&show("collapse same author", "apa", &both,
        &[vec![("smith2021", ""), ("doe2021", ""), ("smith2020", "")]], false));
    // v32: Chicago notes. b1 smith p.45 (full), b2 doe (full), b1 reused (not re-rendered),
    // b3 smith p.50 (short). One CSL citation per b-number, note number = b-number.
    for st in ["chicago-notes", "chicago-shortened-notes"] {
        log.push_str(&show("v32 b-numbers", st, REFS,
            &[vec![("smith2020", "p. 45")], vec![("doe2021", "")], vec![("smith2020", "p. 50")]], true));
    }
    // v41: Chicago keeps one b-number per member: three separate notes.
    log.push_str(&show("v41 chicago adjacent", "chicago-notes", REFS,
        &[vec![("smith2020", "")], vec![("doe2021", "p. 4")], vec![("essay2025", "")]], true));
    // Determinism under disambiguation (hayagriva keeps std HashMaps keyed by pointers):
    // two Smith 2020 books (year suffixes) and a second J. Smith (given-name expansion).
    let dis = r#"
[s1]
type = "book"
title = "Alpha"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}
[s2]
type = "book"
title = "Beta"
author = [{family = "Smith", given = "Jane"}]
issued = {date-parts = [[2020]]}
[s3]
type = "book"
title = "Gamma"
author = [{family = "Smith", given = "John"}]
issued = {date-parts = [[2020]]}
"#;
    log.push_str(&show("disambiguation", "apa", dis,
        &[vec![("s2", ""), ("s1", "")], vec![("s3", "")], vec![("s1", ""), ("s3", ""), ("s2", "")]], false));
    print!("{log}");
    if let Some(path) = std::env::args().nth(1) {
        std::fs::write(path, &log).expect("write");
    }
    // Robustness: a CSL-JSON date range (valid CSL-JSON) through the csl-json path.
    // Last, because it panics in hayagriva and the release profile aborts on panic.
    let range = "[r]\ntype = \"book\"\ntitle = \"T\"\nauthor = [{family = \"A\"}]\nissued = {date-parts = [[2020], [2021]]}\n";
    println!("## date range: issued = {{date-parts = [[2020], [2021]]}}");
    let it = parse_refs(range).expect("refs");
    println!("{:?}", render("apa", &it, &[vec![("r", "")]], false).map(|o| o.clusters[0].html.clone()));
}
