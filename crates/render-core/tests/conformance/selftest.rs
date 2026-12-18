//! Tests of the runner itself, independent of render-core (AN6): the HTML
//! reader, the case reader, the model reader and coverage, and the view
//! derivation on the reference checker's own HTML.

use crate::runner::html::{self, Node};

#[test]
fn an6_html_decodes_the_references_render_core_writes() {
    assert_eq!(
        html::decode("a &amp; b &lt;c&gt; &quot;d&quot; &#x27;e&#39; &#X41;").unwrap(),
        "a & b <c> \"d\" 'e' A"
    );
    assert_eq!(html::decode("AT&T & co; &").unwrap(), "AT&T & co; &");
    assert!(html::decode("&nbsp;").is_err());
    assert!(html::decode("&#x110000;").is_err());
}

#[test]
fn an6_html_builds_a_tree_with_void_elements_and_comments() {
    let src = "<p class=\"a b\" data-x>t&amp;<img src=\"x.png\" alt=\"A &quot;cat&quot;\"><br/><!-- c --></p>";
    let forest = html::parse(src).unwrap();
    let [Node::Element(p)] = forest.as_slice() else {
        panic!("{forest:?}")
    };
    assert_eq!(p.name, "p");
    assert!(p.has_class("b") && !p.has_class("c"));
    assert_eq!(p.attr("data-x"), Some(""));
    assert_eq!(p.text_content(), "t&");
    let img = p.child_elements().next().unwrap();
    assert_eq!(img.attr("alt"), Some("A \"cat\""));
    assert_eq!(
        &src[p.inner.0..p.inner.1],
        &src[src.find("t&amp;").unwrap()..src.rfind("</p>").unwrap()]
    );
    assert!(matches!(p.children.last(), Some(Node::Comment(c)) if c == " c "));
}

#[test]
fn an6_html_refuses_malformed_markup() {
    assert!(html::parse("<p><em>x</p></em>").is_err());
    assert!(html::parse("<p>x").is_err());
    assert!(html::parse("x</p>").is_err());
    assert!(html::parse("<p class=\"x>y</p>").is_err());
}

// --- Views on the oracle's HTML (fixtures/oracle_fixtures.py) -----------------

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::runner::backend::{HeadMeta, Page};
use crate::runner::{case, check_page, check_views, model, views};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/fixtures")
}

/// Every view the runner reads from HTML, derived from the oracle's own
/// article and model for `name`, against the case's expectations.
fn fixture_problems(dir: &Path, name: &str) -> Vec<String> {
    let cases = crate::runner::cases_dir(env!("CARGO_MANIFEST_DIR"));
    let raw = fs::read_to_string(cases.join(format!("{name}.case"))).unwrap();
    let case = case::parse_case(name, &raw, &cases).unwrap();
    let exp: Map<String, Value> = serde_json::from_str(case.section("expect").unwrap()).unwrap();
    let main = fs::read_to_string(dir.join(format!("{name}.html"))).unwrap();
    let model_json: Value =
        serde_json::from_str(&fs::read_to_string(dir.join(format!("{name}.model.json"))).unwrap())
            .unwrap();
    let flat = model::flatten(&model_json).unwrap();
    let views = views::derive(&main, &flat.info).unwrap();
    let page = Page {
        main,
        head: HeadMeta::default(),
        ..Page::default()
    };
    let mut exp_no_meta = exp.clone();
    exp_no_meta.remove("meta");
    let mut results = check_page(&page, &exp_no_meta);
    results.extend(check_views(&views, &flat, &exp));
    if let Some(want) = exp.get("anchors") {
        results.push((
            "anchors",
            crate::runner::compare(&flat.anchors_view(), want),
        ));
    }
    if let Some(want) = exp.get("numbers") {
        results.push(("numbers", crate::runner::compare(&flat.numbers, want)));
    }
    results
        .into_iter()
        .filter_map(|(key, r)| r.err().map(|e| format!("{name} {key}: {e}")))
        .collect()
}

/// The runner's HTML views reproduce every expectation from the oracle's
/// own markup (spec §3.2, §5.2): the derivation is right before render-core
/// is judged by it.
#[test]
fn an6_views_reproduce_the_oracle_from_its_html() {
    let dir = fixtures_dir();
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            name.strip_suffix(".html").map(str::to_owned)
        })
        .collect();
    names.sort();
    assert!(names.len() >= 10, "{names:?}");
    let problems: Vec<String> = names
        .iter()
        .flat_map(|n| fixture_problems(&dir, n))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// --- Case reader and envelope helpers (spec §5.2, §1.10) -----------------------

#[test]
fn an6_case_reader_reads_headers_sections_and_trailing_lines() {
    let raw = "name: x\ncovers: AN1 E-MATH\nkind: model\n----- source\nA\n\n\n----- expect\n{\"valid\": true}\n";
    let c = case::parse_case("x", raw, Path::new(".")).unwrap();
    assert_eq!(c.covers(), ["AN1", "E-MATH"]);
    assert!(c.is_model() && !c.canonical_yes());
    assert_eq!(c.style(), "chicago");
    assert_eq!(c.section("source"), Some("A\n"));
    assert_eq!(c.section("expect"), Some("{\"valid\": true}\n"));
}

#[test]
fn an6_case_reader_finds_all_cases_in_name_order() {
    let cases = case::read_cases(&crate::runner::cases_dir(env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert_eq!(cases.len(), 96);
    let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
    for c in &cases {
        let exp: Value = serde_json::from_str(c.section("expect").unwrap()).unwrap();
        assert!(exp["valid"].is_boolean(), "{}", c.name);
        assert!(c.section("source").is_some(), "{}", c.name);
    }
}

#[test]
fn an6_with_id_keeps_an_id_or_adds_one() {
    let (s, id) = case::with_id("+++\nid = \"mine\"\n+++\n::: title\nT\n:::\n", "fb");
    assert_eq!(
        (s.as_str(), id.as_str()),
        ("+++\nid = \"mine\"\n+++\n::: title\nT\n:::\n", "mine")
    );
    let (s, id) = case::with_id("+++\ndate = 2025-01-01\n+++\n::: title\nT\n:::\n", "fb");
    assert_eq!(
        s,
        "+++\nid = \"fb\"\ndate = 2025-01-01\n+++\n::: title\nT\n:::\n"
    );
    assert_eq!(id, "fb");
    let (s, _) = case::with_id("\u{feff}::: title\r\nT\r\n:::\r\n", "fb");
    assert_eq!(s, "+++\nid = \"fb\"\n+++\n::: title\nT\n:::\n");
    let (_, id) = case::with_id("+++\n[extra]\nid = \"no\"\n+++\n", "fb");
    assert_eq!(id, "fb");
}

#[test]
fn an6_parts_split_unescape_and_remove() {
    let src = "+++\nx = 1\n+++\n::: title\nT\n:::\n\n::: body\na\n\\:::\n\\\\::: b\n:::\n::: notes\n[^n1]: one \n[^n2]:two\n:::\n";
    let parts = case::split_parts(src).unwrap();
    let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["title", "body", "notes"]);
    assert_eq!(parts[1].text, "a\n:::\n\\::: b\n");
    let (without, notes) = case::remove_part(src, "notes").unwrap();
    assert_eq!(
        without,
        "+++\nx = 1\n+++\n::: title\nT\n:::\n\n::: body\na\n\\:::\n\\\\::: b\n:::\n"
    );
    let defs = case::note_definitions(&notes.unwrap()).unwrap();
    assert_eq!(
        defs,
        [
            ("n1".to_owned(), "one".to_owned()),
            ("n2".to_owned(), "two".to_owned())
        ]
    );
    assert!(case::split_parts("::: title\nT\n").is_err());
    assert!(case::note_definitions("not one").is_err());
}

// --- Model reading and coverage (spec §5.4; docs/dev/entry-model.md) -----------

/// Removes every `ann` from a model's span parts.
fn strip_ann(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("ann");
            m.values_mut().for_each(strip_ann);
        }
        Value::Array(a) => a.iter_mut().for_each(strip_ann),
        _ => {}
    }
}

/// The coverage the atoms of `flat` carry, as `[part, gs, ge]` runs.
fn coverage_of(flat: &model::Flat) -> model::Coverage {
    let mut cov = model::Coverage::new();
    for part in model::SPAN_PARTS {
        for (k, atom) in flat.atoms(part).iter().enumerate() {
            for id in &atom.ann {
                let ranges = cov.entry(id.clone()).or_default();
                match ranges.last_mut() {
                    Some((p, _, ge)) if p == part && *ge == k => *ge = k + 1,
                    _ => ranges.push((part.to_owned(), k, k + 1)),
                }
            }
        }
    }
    cov
}

/// Taking the coverage off each oracle model and writing it back with
/// `apply_coverage` gives the oracle's model again: the runner counts atoms
/// as the model contract does and splits items where coverage changes.
#[test]
fn an6_coverage_round_trips_on_the_oracle_models() {
    let dir = fixtures_dir();
    let mut n = 0;
    for e in fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        if !path.to_string_lossy().ends_with(".model.json") {
            continue;
        }
        let want: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let cov = coverage_of(&model::flatten(&want).unwrap());
        let mut got = want.clone();
        for part in model::SPAN_PARTS {
            strip_ann(&mut got[part]);
        }
        model::apply_coverage(&mut got, &cov).unwrap();
        for part in model::SPAN_PARTS {
            assert_eq!(got[part], want[part], "{} {part}", path.display());
        }
        n += 1;
    }
    assert!(n >= 10);
}

#[test]
fn an6_coverage_refuses_to_split_an_atom_item() {
    let mut m = json!({"title": [{"type": "hard_break", "ann": []}], "body": []});
    let cov = model::parse_coverage(r#"{"a": [["title", 0, 1]]}"#).unwrap();
    assert!(model::apply_coverage(&mut m, &cov).is_err());
    let mut m = json!({"title": [{"text": "ab"}], "body": []});
    let cov = model::parse_coverage(r#"{"a": [["title", 1, 2]], "b": [["title", 0, 2]]}"#).unwrap();
    model::apply_coverage(&mut m, &cov).unwrap();
    assert_eq!(
        m["title"],
        json!([{"text": "a", "ann": ["b"]}, {"text": "b", "ann": ["b", "a"]}])
    );
    let cov = model::parse_coverage(r#"{"a": [["title", 0, 9]]}"#).unwrap();
    assert!(model::apply_coverage(&mut json!({"title": [{"text": "ab"}]}), &cov).is_err());
}

#[test]
fn an6_notes_go_in_as_plain_text_only() {
    let mut m = json!({});
    model::put_notes(&mut m, &[("n1".to_owned(), "plain words.".to_owned())]).unwrap();
    assert_eq!(m["notes"], json!({"n1": [{"text": "plain words."}]}));
    assert!(model::put_notes(&mut m, &[("n1".to_owned(), "*x*".to_owned())]).is_err());
}

// --- Judging deferrals (phase 08 decision A) -----------------------------------

fn deferred_report(pass: Option<(&str, &str)>) -> crate::runner::Report {
    use crate::runner::deferrals::DEFERRED_CASES;
    use crate::runner::{CaseReport, Check, Outcome, Report};
    let mut cases: Vec<CaseReport> = Vec::new();
    for d in DEFERRED_CASES {
        if cases.last().is_none_or(|c| c.name != d.case) {
            cases.push(CaseReport {
                name: d.case.to_owned(),
                covers: vec!["AN1".to_owned()],
                checks: vec![Check {
                    key: "valid".to_owned(),
                    outcome: Outcome::Pass,
                }],
            });
        }
        let outcome = if pass == Some((d.case, d.key)) {
            Outcome::Pass
        } else {
            Outcome::Fail("still missing".to_owned())
        };
        if let Some(c) = cases.last_mut() {
            c.checks.push(Check {
                key: d.key.to_owned(),
                outcome,
            });
        }
    }
    cases.push(CaseReport {
        name: "v99_plain".to_owned(),
        covers: vec!["AN2".to_owned()],
        checks: vec![
            Check {
                key: "markers".to_owned(),
                outcome: Outcome::Pass,
            },
            Check {
                key: "cites".to_owned(),
                outcome: Outcome::Skipped(10),
            },
        ],
    });
    Report {
        backend: "test",
        cases,
        transcript: String::new(),
    }
}

#[test]
fn an6_deferred_checks_must_still_fail() {
    use crate::runner::report::{Status, evaluate};
    let eval = evaluate(&deferred_report(None));
    assert!(eval.problems.is_empty(), "{:?}", eval.problems);
    assert!(
        eval.status
            .iter()
            .any(|(n, s)| n == "v99_plain" && *s == Status::Pass)
    );
    assert!(
        eval.status
            .iter()
            .filter(|(n, _)| n != "v99_plain")
            .all(|(_, s)| *s == Status::Deferred)
    );
    assert!(eval.text.contains("cases pass,"));

    // Any row will do; the table only shrinks.
    let Some(row) = crate::runner::deferrals::DEFERRED_CASES.last() else {
        return;
    };
    let eval = evaluate(&deferred_report(Some((row.case, row.key))));
    assert_eq!(eval.problems.len(), 1, "{:?}", eval.problems);
    assert!(
        eval.problems[0].contains("remove the deferral"),
        "{}",
        eval.problems[0]
    );
    assert!(
        eval.status
            .iter()
            .any(|(n, s)| n == row.case && *s == Status::Fail)
    );
}

#[test]
fn an6_a_deferral_without_its_check_is_stale() {
    // The first row's case, with every check of it gone.
    let rows = crate::runner::deferrals::DEFERRED_CASES;
    let Some(row) = rows.first() else {
        return;
    };
    let mut report = deferred_report(None);
    report.cases.retain(|c| c.name != row.case);
    let eval = crate::runner::report::evaluate(&report);
    let n = rows.iter().filter(|d| d.case == row.case).count();
    assert_eq!(eval.problems.len(), n, "{:?}", eval.problems);
    assert!(
        eval.problems[0].starts_with(&format!("{} {}", row.case, row.key)),
        "{:?}",
        eval.problems
    );
}

// --- Transcript ----------------------------------------------------------------

#[test]
fn an6_json_strings_and_diffs() {
    assert_eq!(
        crate::runner::js("a\"b\\c\nd\u{1}é"),
        "\"a\\\"b\\\\c\\nd\\u0001é\""
    );
    assert_eq!(
        crate::runner::text_diff("a\nb", "a\nc"),
        "line 2: got \"b\", expected \"c\""
    );
    assert_eq!(
        crate::runner::value_diff(&json!({"a": [1, 2]}), &json!({"a": [1, 3]}), ""),
        Some("/a/1: got 2, expected 3".to_owned())
    );
}

/// Two native runs give the same transcript byte for byte (spec §5.8; the
/// wasm test compares native against wasm the same way).
#[test]
fn an6_transcript_is_deterministic() {
    use crate::runner::native::NativeBackend;
    let dir = crate::runner::cases_dir(env!("CARGO_MANIFEST_DIR"));
    let a = crate::runner::run(&mut NativeBackend::new(), &dir).unwrap();
    let b = crate::runner::run(&mut NativeBackend::new(), &dir).unwrap();
    assert_eq!(a.cases.len(), 96);
    assert_eq!(
        a.transcript
            .lines()
            .filter(|l| l.starts_with("### "))
            .count(),
        96
    );
    assert!(
        a.transcript == b.transcript,
        "the transcript differs between runs"
    );
    assert_eq!(a.cases, b.cases);
}

// --- Citation views ------------------------------------------------------------

/// Spec §5.8 (phase 10): the citation views are compared structurally and
/// cross-checked against the article, so a marker out of body order, a
/// list item missing or a back link to the wrong citation fails.
#[test]
fn an6_citation_views_cross_check_the_article() {
    use crate::runner::cites;
    use crate::runner::model::{Cite, Flat};
    use crate::runner::views::Views;
    let marker = |n: usize, b: &str| {
        format!(
            "<a class=\"cite\" href=\"#cite-{b}\" id=\"cite-ref-{n}\" data-cite=\"{b}\" \
             aria-describedby=\"cite-{b}-text\">[{b}]</a>"
        )
    };
    let item = |b: &str, back: usize| {
        format!(
            "<li id=\"cite-{b}\" data-cite=\"{b}\"><span class=\"cite-label\">{b}.</span> \
             <span class=\"cite-text\" id=\"cite-{b}-text\">N.</span> <a class=\"cite-back\" \
             href=\"#cite-ref-{back}\" aria-label=\"Back\">\u{21a9}</a></li>"
        )
    };
    let bib = "<li id=\"ref-doe2021\"><span id=\"reftext-doe2021\">D.</span></li>\
               <li id=\"ref-smith2020\"><span id=\"reftext-smith2020\">S.</span></li>";
    let mut flat = Flat::default();
    flat.info.cites = ["smith2020", "doe2021", "smith2020"]
        .iter()
        .enumerate()
        .map(|(atom, k)| Cite {
            key: (*k).to_owned(),
            atom,
        })
        .collect();
    let model = json!({
        "cites": ["b1", "b2", "b1"],
        "list": [
            {"b": "b1", "key": "smith2020", "locator": "p. 45", "form": "full"},
            {"b": "b2", "key": "doe2021", "locator": "", "form": "full"},
        ],
        "groups": [],
    });
    let exp = json!({
        "cites": ["b1", "b2", "b1"],
        "citation_list": {"b1": ["smith2020", "p. 45", "full"], "b2": ["doe2021", "", "full"]},
        "bibliography": ["doe2021", "smith2020"],
        "cite_groups": [],
    });
    let exp = exp.as_object().unwrap();
    let run = |html: &str| {
        cites::check(html, &Views::default(), &flat, Some(&model), "chicago", exp)
            .into_iter()
            .map(|(k, r)| (k, r.is_ok()))
            .collect::<Vec<_>>()
    };
    let good = format!(
        "{}{}{}<ol>{}{}</ol>{bib}",
        marker(1, "b1"),
        marker(2, "b2"),
        marker(3, "b1"),
        item("b1", 1),
        item("b2", 2)
    );
    assert_eq!(
        run(&good),
        [
            ("cites", true),
            ("citation_list", true),
            ("bibliography", true),
            ("cite_groups", true)
        ]
    );
    let swapped = good.replace("id=\"cite-ref-2\"", "id=\"cite-ref-9\"");
    assert_eq!(run(&swapped)[0], ("cites", false));
    let wrong_back = good.replace("href=\"#cite-ref-2\"", "href=\"#cite-ref-3\"");
    assert_eq!(run(&wrong_back)[1], ("citation_list", false));
    let reordered = good.replace(bib, "");
    assert_eq!(run(&reordered)[2], ("bibliography", false));
    // APA: no list, and the markers carry keys.
    let apa = cites::check(&good, &Views::default(), &flat, Some(&model), "apa", exp);
    assert!(apa.iter().take(2).all(|(_, r)| r.is_err()), "{apa:?}");
}

/// The excerpt view (spec §5.2 `excerpts`, §7.5; T8.6): it reads the date
/// and link from the figure, and refuses a figure that loads its source's
/// media, shows another date, drops an omitted item or cites no source.
#[test]
fn an6_excerpt_view_cross_checks_the_figure() {
    use crate::runner::excerpts;
    let figure = |inner: &str, time: &str| {
        format!(
            "<figure class=\"ex\" data-ex=\"q1\"><blockquote cite=\"https://example.org/essay\">\
             {inner}</blockquote><figcaption class=\"ex-attr\">Source: <a \
             href=\"https://example.org/essay#:~:text=x\">E</a>, as of {time}.</figcaption>\
             </figure><ol><li id=\"ref-essay2025\"><span>E.</span></li></ol>"
        )
    };
    let date = "<time datetime=\"2026-12-10\">2026-12-10</time>";
    let good =
        "<p>T</p><img src=\"q1-fig1.png\"><span class=\"ex-omitted\">[Ad: not copied]</span>";
    let exp = json!({"excerpts": {"q1": {
        "as_of": "2026-12-10", "ref": "essay2025", "link": "https://example.org/essay#:~:text=x",
        "media": {"https://example.org/fig1.png": "copy", "https://example.org/ad.png": "omit"},
    }}});
    let exp = exp.as_object().unwrap();
    let run = |main: &str| excerpts::check(main, exp).unwrap();
    assert_eq!(run(&figure(good, date)), Ok(()));
    let hotlinked = good.replace("q1-fig1.png", "https://example.org/fig1.png");
    assert!(run(&figure(&hotlinked, date)).is_err());
    let no_omit = "<p>T</p><img src=\"q1-fig1.png\">";
    assert!(run(&figure(no_omit, date)).is_err());
    let rooted = good.replace("q1-fig1.png", "/q1-fig1.png");
    assert!(run(&figure(&rooted, date)).is_err());
    let shown = "<time datetime=\"2026-12-10\">10 Dec 2026</time>";
    assert!(run(&figure(good, shown)).is_err());
    let later = "<time datetime=\"2026-12-11\">2026-12-11</time>";
    assert!(run(&figure(good, later)).is_err());
    let unlisted = figure(good, date).replace("ref-essay2025", "ref-other");
    assert!(run(&unlisted).is_err());
    assert!(run("<p>No figure.</p>").is_err());
    assert!(excerpts::check("", &Map::new()).is_none());
}

/// Phase 11 decision E: a fragment's `<cite>` is compared by its place, so
/// Hayagriva's text and the checker's stand-in agree, while a missing or
/// extra `<cite>`, or any other difference, doesn't.
#[test]
fn an6_fragments_compare_cites_by_place() {
    use crate::runner::fragments::{check, copy_of, without_cite_text};
    use serde_json::json;
    assert_eq!(
        without_cite_text("<p>A <cite>(Smith, <i>M</i>, 45)</cite>, b <cite>(Doe)</cite>.</p>"),
        "<p>A <cite>…</cite>, b <cite>…</cite>.</p>"
    );
    let hash = format!("sha256-{}", "0".repeat(64));
    let div = |copy: &str| {
        format!(
            "<div class=\"tx\" data-tx-entry=\"e\" data-tx-anchor=\"k\" data-tx-src=\"blog/e/\" \
             data-tx-hash=\"{hash}\">{copy}</div>"
        )
    };
    assert_eq!(copy_of(&div("<p>x</p>"), "k"), Ok("<p>x</p>"));
    assert!(copy_of(&div("<p>x</p>"), "j").is_err());
    assert!(copy_of(&div("").replace(&hash, "md5-0"), "k").is_err());
    assert!(copy_of(&div("").replace("blog/e/", "https://x.example/"), "k").is_err());
    assert!(copy_of(&div("").replace("blog/e/", "/blog/e/"), "k").is_err());
    assert!(copy_of("<p class=\"tx-missing\">x</p>", "k").is_err());
    let want = json!({"k": "<p>See <cite>(Smith, Margins, p. 45)</cite>.</p>"});
    let ok = check(&want, |_| {
        Ok(div("<p>See <cite>(Smith, <i>Margins</i>, 45)</cite>.</p>"))
    });
    assert_eq!(ok, Ok(()));
    let extra = check(&want, |_| {
        Ok(div("<p>See <cite>(S)</cite> <cite>(D)</cite>.</p>"))
    });
    assert!(extra.is_err());
    let other = check(&want, |_| Ok(div("<p>See <cite>(S)</cite>!</p>")));
    assert!(other.is_err());
}

/// Phase 13 decision E (spec §7.1 amendment): the embedded copy's relative
/// pictures point at the source page's files, `data-tx-src` first, so the
/// expectation is compared in that form; a URL, an absolute path and a
/// fragment stay, and a copy that kept `cat.png` fails.
#[test]
fn an6_fragments_pictures_point_at_the_source_page() {
    use crate::runner::fragments::{check, tx_src, with_pictures_from};
    use serde_json::json;
    let hash = format!("sha256-{}", "0".repeat(64));
    let div = |copy: &str| {
        format!(
            "<div class=\"tx\" data-tx-entry=\"e\" data-tx-anchor=\"k\" data-tx-src=\"../e/\" \
             data-tx-hash=\"{hash}\">{copy}</div>"
        )
    };
    assert_eq!(tx_src(&div("")), Some("../e/"));
    assert_eq!(
        with_pictures_from(
            "<p><img src=\"a b.png\" alt=\"\"><img src=\"https://x.example/c.png\" alt=\"\">\
             <img src=\"/d.png\" alt=\"\"><img src=\"#e\" alt=\"\"></p>",
            "../e/"
        ),
        "<p><img src=\"../e/a b.png\" alt=\"\"><img src=\"https://x.example/c.png\" alt=\"\">\
         <img src=\"/d.png\" alt=\"\"><img src=\"#e\" alt=\"\"></p>"
    );
    let want = json!({"k": "<figure><img src=\"cat.png\" alt=\"A cat\"></figure>"});
    let moved = check(&want, |_| {
        Ok(div(
            "<figure><img src=\"../e/cat.png\" alt=\"A cat\"></figure>",
        ))
    });
    assert_eq!(moved, Ok(()));
    let kept = check(&want, |_| {
        Ok(div("<figure><img src=\"cat.png\" alt=\"A cat\"></figure>"))
    });
    assert!(kept.is_err());
}
