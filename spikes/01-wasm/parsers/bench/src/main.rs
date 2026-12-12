//! S13 Markdown parser spike: pulldown-cmark 0.13.6 vs comrak 1.4.0 against
//! spec §1.7 (atoms) and §1.8 (math). Throwaway; see planning/spikes/S13-markdown-parser.md.
//!
//! cargo run --release --locked -p s13-bench -- <command>
//!   conformance corpus/oracle   atoms vs the annref.py oracle, every case part
//!   consistency corpus/gfm ...  atom self-consistency on wider Markdown
//!   features                    GFM tables, task lists, strikethrough, footnotes per part
//!   math                        built-in math of each parser vs the §1.8 tokenizer
//!   quadratic [scale]           pathological-input timings (2 s budget)
//!   determinism                 same input twice -> byte-identical atoms and HTML

mod atoms;
mod cm;
mod corpus;
mod math;
mod pd;

use atoms::{check, render, Atom};
use std::time::Instant;

/// Per-part parse settings (spec A2: footnotes off in title, subtitle, body).
pub struct Profile {
    pub footnotes: bool,
    pub gfm_autolink: bool,
}

// GFM autolink literals off: the oracle reads bare URLs as text, and pulldown-cmark
// has no autolink-literal extension (see the report, design impact).
const BODY: Profile = Profile { footnotes: false, gfm_autolink: false };

#[derive(Clone, Copy, Debug, PartialEq)]
enum P {
    Pulldown,
    Comrak,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum M {
    /// The parser's own dollar-math extension.
    Builtin,
    /// The §1.8 tokenizer through the two-pass mask plug-in.
    Mask,
}

fn raw(p: P, src: &str, prof: &Profile, math: bool) -> (Vec<Atom>, atoms::Shape, Vec<String>) {
    match p {
        P::Pulldown => {
            let o = pd::atomize(src, prof, math);
            (o.atoms, o.shape, o.errors)
        }
        P::Comrak => {
            let o = cm::atomize(src, prof, math);
            (o.atoms, o.shape, o.errors)
        }
    }
}

fn atomize(p: P, m: M, src: &str, prof: &Profile) -> (Vec<Atom>, Vec<String>) {
    match m {
        M::Builtin => {
            let (a, _, e) = raw(p, src, prof, true);
            (a, e)
        }
        M::Mask => {
            let (_, shape, mut e1) = raw(p, src, prof, false);
            let f = math::tokenize(src, &shape);
            let masked = math::mask(src, &f);
            let (a, _, e2) = raw(p, &masked, prof, false);
            e1.extend(e2);
            (math::merge(a, &f), e1)
        }
    }
}

fn html(p: P, src: &str) -> String {
    match p {
        P::Pulldown => {
            let mut s = String::new();
            pulldown_cmark::html::push_html(&mut s, pulldown_cmark::Parser::new_ext(src, pd::options(&BODY, true)));
            s
        }
        P::Comrak => comrak::markdown_to_html(src, &cm::options(&BODY, true)),
    }
}

fn conformance(dir: &str) {
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("oracle dir").flatten()
        .map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
    files.sort();
    for p in [P::Pulldown, P::Comrak] {
        for m in [M::Builtin, M::Mask] {
            let (mut ok, mut bad) = (0, vec![]);
            for f in &files {
                let src = std::fs::read_to_string(f).expect("read");
                let want = std::fs::read_to_string(f.with_extension("atoms")).expect("atoms");
                let (got, errs) = atomize(p, m, &src, &BODY);
                let got_s = render(&got);
                if got_s == want && errs.is_empty() {
                    ok += 1;
                } else {
                    let first = got_s.lines().zip(want.lines()).position(|(a, b)| a != b)
                        .unwrap_or(got_s.lines().count().min(want.lines().count()));
                    bad.push(format!("  {}: line {}: got {:?} want {:?} {}",
                        f.file_name().unwrap_or_default().to_string_lossy(), first + 1,
                        got_s.lines().nth(first), want.lines().nth(first),
                        if errs.is_empty() { String::new() } else { format!("errs={errs:?}") }));
                }
            }
            println!("{p:?}/{m:?}: {ok}/{} parts match the oracle", files.len());
            for b in &bad {
                println!("{b}");
            }
        }
    }
}

fn consistency(paths: &[String]) {
    let mut files = vec![];
    for p in paths {
        let md = std::path::Path::new(p);
        if md.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(md).expect("dir").flatten().map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(md.to_path_buf());
        }
    }
    for p in [P::Pulldown, P::Comrak] {
        for m in [M::Builtin, M::Mask] {
            let (mut n, mut bad) = (0, 0);
            for f in &files {
                let src = std::fs::read_to_string(f).expect("read");
                let (a, errs) = atomize(p, m, &src, &BODY);
                let errs: Vec<_> = errs.into_iter().chain(check(&src, &a)).collect();
                n += a.len();
                if !errs.is_empty() {
                    bad += errs.len();
                    for e in errs.iter().take(4) {
                        println!("  {p:?}/{m:?} {}: {e}", f.display());
                    }
                }
            }
            println!("{p:?}/{m:?}: {} files, {n} atoms, {bad} inconsistent", files.len());
        }
    }
    // Cross-parser differential (mask mode): where do the two parsers disagree?
    for f in &files {
        let src = std::fs::read_to_string(f).expect("read");
        let a = atomize(P::Pulldown, M::Mask, &src, &BODY).0;
        let b = atomize(P::Comrak, M::Mask, &src, &BODY).0;
        let only_a: Vec<_> = a.iter().filter(|x| !b.contains(x)).collect();
        let only_b: Vec<_> = b.iter().filter(|x| !a.contains(x)).collect();
        println!("diff {}: {} only-pulldown, {} only-comrak", f.display(), only_a.len(), only_b.len());
        for x in only_a.iter().take(6) {
            println!("    pulldown {} {}..{} {:?}", x.kind, x.start, x.end, &src[x.start..x.end]);
        }
        for x in only_b.iter().take(6) {
            println!("    comrak   {} {}..{} {:?}", x.kind, x.start, x.end, &src[x.start..x.end]);
        }
    }
}

fn features() {
    let doc = "| a | b |\n|---|---|\n| ~~x~~ | `y` |\n\n- [ ] todo\n- [x] done\n\nText[^n] and ~~gone~~.\n\n[^n]: A footnote.\n";
    for p in [P::Pulldown, P::Comrak] {
        for fns in [false, true] {
            let prof = Profile { footnotes: fns, gfm_autolink: true };
            let (tables, tasks, strike, fref) = match p {
                P::Pulldown => { let o = pd::atomize(doc, &prof, true); (o.tables, o.tasks, o.strike, o.footnote_refs) }
                P::Comrak => { let o = cm::atomize(doc, &prof, true); (o.tables, o.tasks, o.strike, o.footnote_refs) }
            };
            println!("{p:?} footnotes={fns}: tables={tables} tasks={tasks} strike={strike} footnote_refs={fref}");
        }
    }
    // Spec §1.6: with footnotes off, `[^x]` is literal text in title, subtitle and body.
    let lit = "See [^a] here.\n\n[^a]: https://example.org/\n";
    for p in [P::Pulldown, P::Comrak] {
        let h = match p {
            P::Pulldown => { let mut s = String::new(); pulldown_cmark::html::push_html(&mut s, pulldown_cmark::Parser::new_ext(lit, pd::options(&BODY, false))); s }
            P::Comrak => comrak::markdown_to_html(lit, &cm::options(&BODY, false)),
        };
        println!("{p:?} footnotes off, {lit:?} ->\n{h}");
    }
    // Spec §1.3: title and subtitle are one paragraph of inline content. Neither
    // parser has an inline-only entry point; block syntax at the start is parsed as blocks.
    for t in ["# Not a heading\n", "1. Not a list\n", "> Not a quote\n", "---\n", "    not code\n"] {
        for p in [P::Pulldown, P::Comrak] {
            println!("{p:?} title {t:?} -> {}", html(p, t).trim());
        }
    }
    let auto = "Visit www.example.org or https://example.org/x today.\n";
    for p in [P::Pulldown, P::Comrak] {
        println!("{p:?} GFM autolink literal -> {}", html(p, auto).trim());
    }
}

fn math_cmp() {
    let mut agree = [0usize; 2];
    let cases = corpus::math_cases();
    println!("| # | input | §1.8 reference (mask) | pulldown built-in | comrak built-in | comrak mask |");
    println!("|---|---|---|---|---|---|");
    for (i, c) in cases.iter().enumerate() {
        let show = |a: &[Atom]| a.iter().filter(|x| matches!(x.kind, atoms::Kind::Math | atoms::Kind::MathD))
            .map(|x| format!("`{}`", &c[x.start..x.end])).collect::<Vec<_>>().join(" ");
        let reference = show(&atomize(P::Pulldown, M::Mask, c, &BODY).0);
        let pb = show(&atomize(P::Pulldown, M::Builtin, c, &BODY).0);
        let cb = show(&atomize(P::Comrak, M::Builtin, c, &BODY).0);
        let cmk = show(&atomize(P::Comrak, M::Mask, c, &BODY).0);
        agree[0] += usize::from(pb == reference);
        agree[1] += usize::from(cb == reference);
        let mark = |x: &str| if x == reference { x.to_string() } else { format!("**{x}** (differs)") };
        println!("| {} | `{}` | {} | {} | {} | {} |", i + 1, c.trim_end().replace('\n', "⏎").replace('|', "\\|"),
            reference, mark(&pb), mark(&cb), mark(&cmk));
    }
    println!("\npulldown built-in agrees on {}/{}; comrak built-in agrees on {}/{}", agree[0], cases.len(), agree[1], cases.len());
}

fn quadratic(scale: usize) {
    println!("| input | bytes | pulldown atoms+mask ms | pulldown html ms | comrak atoms+mask ms | comrak html ms |");
    println!("|---|---|---|---|---|---|");
    for (name, src) in corpus::quadratic(scale) {
        let t = |f: &dyn Fn()| { let s = Instant::now(); f(); s.elapsed().as_secs_f64() * 1000.0 };
        let pa = t(&|| { std::hint::black_box(atomize(P::Pulldown, M::Mask, &src, &BODY)); });
        let ph = t(&|| { std::hint::black_box(html(P::Pulldown, &src)); });
        let ca = t(&|| { std::hint::black_box(atomize(P::Comrak, M::Mask, &src, &BODY)); });
        let ch = t(&|| { std::hint::black_box(html(P::Comrak, &src)); });
        let flag = |x: f64| if x > 2000.0 { format!("**{x:.1}**") } else { format!("{x:.1}") };
        println!("| {name} | {} | {} | {} | {} | {} |", src.len(), flag(pa), flag(ph), flag(ca), flag(ch));
    }
}

fn determinism(out: Option<&String>) {
    let mut inputs: Vec<String> = corpus::math_cases().into_iter().map(String::from).collect();
    for (_, s) in corpus::quadratic(1) {
        inputs.push(s);
    }
    for d in ["corpus/gfm", "corpus/oracle"] {
        if let Ok(rd) = std::fs::read_dir(d) {
            let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
            v.sort();
            inputs.extend(v.iter().filter_map(|p| std::fs::read_to_string(p).ok()));
        }
    }
    for p in [P::Pulldown, P::Comrak] {
        let run = || inputs.iter().map(|s| format!("{}{}", render(&atomize(p, M::Mask, s, &BODY).0), html(p, s))).collect::<String>();
        let (a, b) = (run(), run());
        println!("{p:?}: {} inputs, {} output bytes, identical = {}", inputs.len(), a.len(), a == b);
        if let Some(path) = out {
            // Cross-process check: compare these files from two runs (random hash seeds differ).
            std::fs::write(format!("{path}.{p:?}"), &a).expect("write");
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("conformance") => conformance(args.get(2).map_or("corpus/oracle", String::as_str)),
        Some("consistency") => consistency(&args[2..]),
        Some("features") => features(),
        Some("math") => math_cmp(),
        Some("quadratic") => quadratic(args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1)),
        Some("determinism") => determinism(args.get(2)),
        Some("write-math-cases") => {
            std::fs::create_dir_all("corpus/math").expect("mkdir");
            for (i, c) in corpus::math_cases().iter().enumerate() {
                std::fs::write(format!("corpus/math/m{:02}.md", i + 1), c).expect("write");
            }
        }
        Some("dump") => {
            let src = std::fs::read_to_string(&args[2]).expect("read");
            for p in [P::Pulldown, P::Comrak] {
                for m in [M::Builtin, M::Mask] {
                    let (a, e) = atomize(p, m, &src, &BODY);
                    println!("--- {p:?}/{m:?} errs={e:?}");
                    for x in a {
                        println!("{} {}..{} {:?}", x.kind, x.start, x.end, &src[x.start..x.end]);
                    }
                }
            }
        }
        _ => eprintln!("usage: s13-bench conformance|consistency|features|math|quadratic|determinism|dump"),
    }
}
