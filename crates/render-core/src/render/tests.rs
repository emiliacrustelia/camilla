//! Markup tests. The conformance suite (`tests/conformance`) checks every
//! case's `html_has` and `html_lacks`; these pin whole documents.

use super::*;
use crate::annotate::analyse;

/// The style when a test doesn't depend on it.
const C: CitationStyle = CitationStyle::Chicago;

const SPEC: &str = include_str!("../../../../planning/design/annotation-syntax.md");
const EX1: &str =
    include_str!("../../../../planning/design/annotation_ref/examples/ex1-on-margins.md");

fn entry(body: &str, notes: &str) -> String {
    let notes = if notes.is_empty() {
        String::new()
    } else {
        format!("::: notes\n{notes}:::\n")
    };
    format!("+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n{notes}")
}

fn body_html(src: &str) -> String {
    let doc = analyse(src);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    render(&doc, C).expect("renders").body
}

/// The HTML block that follows `**HTML** (output of `annref.py render`,
/// unedited):` in spec §6.1.
fn spec_example_1_html() -> &'static str {
    let at = SPEC
        .find("**HTML** (output of `annref.py render`, unedited):")
        .expect("spec §6.1 HTML heading");
    let rest = SPEC.get(at..).expect("tail");
    let start = rest.find("```html\n").expect("html fence") + "```html\n".len();
    let rest = rest.get(start..).expect("block");
    let end = rest.find("\n```").expect("closing fence");
    rest.get(..end).expect("html")
}

#[test]
fn spec_6_1_worked_example_1_renders_exactly() {
    let doc = analyse(EX1);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let got = render_html(&doc, C).expect("renders");
    assert_eq!(got, spec_example_1_html());
}

/// 01 §4.3, 04 M9 (DEC-24 follow-up): an article over the `main` cap is
/// `E-BUDGET`; at exactly the cap it renders. The whole article counts for
/// `render-preview`, the parts together for `content.annotated`, and a
/// cap passed in the header, the body or the notes is refused alike.
#[test]
fn m9_an_article_over_the_main_cap_is_e_budget() {
    assert_eq!(MAX_MAIN_BYTES, 16 << 20);
    let doc = analyse(EX1);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let refused = |r: Result<String, Vec<Diagnostic>>| {
        let ds = r.expect_err("over the cap");
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert_eq!(ds[0].code, E_BUDGET, "{ds:?}");
        assert_eq!(ds[0].origin, model::Origin::RenderCore, "{ds:?}");
    };
    let html = render_html(&doc, C).expect("renders");
    assert_eq!(
        render_html_capped(&doc, C, html.len(), None).as_ref(),
        Ok(&html)
    );
    refused(render_html_capped(&doc, C, html.len() - 1, None));
    refused(render_html_capped(&doc, C, 10, None));
    let a = render(&doc, C).expect("renders");
    let (h, b, n) = (a.header.len(), a.body.len(), a.notes.len());
    assert!(h > 0 && b > 0 && n > 0);
    assert_eq!(render_capped(&doc, C, h + b + n, None).as_ref(), Ok(&a));
    for cap in [h - 1, h + b - 1, h + b + n - 1] {
        refused(render_capped(&doc, C, cap, None).map(|_| String::new()));
    }
}

/// What the writer holds when it stops at `cap`, and the whole article's
/// length.
fn written_at_cap(doc: &Doc, cap: usize) -> (usize, usize) {
    let whole = render_html(doc, C).expect("renders").len();
    let budget = Budget::new(cap);
    let views = views(doc, &budget, None, None);
    let mut html = String::new();
    let mut out = Lines::new(&mut html);
    write_header(&views, &mut out);
    write_body(&views, &mut out);
    write_notes(doc, &budget, None, &mut out);
    budget.done(html.len());
    assert!(budget.check().is_err(), "over the cap");
    (html.len(), whole)
}

/// 04 M9 (DEC-24 follow-up): past the `main` cap the writer stops within
/// one unit, whatever the article's shape: list items, table rows, the
/// cells of one wide row under an annotation, and notes. Each case writes
/// far more than the cap when whole, so a writer that went on past the cap
/// fails here.
#[test]
fn m9_the_writer_stops_soon_after_the_cap() {
    const CAP: usize = 4096;
    const SLACK: usize = 1024;
    let around = |blocks: &str| {
        entry(
            &format!("[]{{ann-start=a}}x\n\n{blocks}\nx[]{{ann-end=a}}\n"),
            "[^a]: n\n",
        )
    };
    let wide = format!("|{}\n|{}\n", "c|".repeat(3000), "-|".repeat(3000));
    let notes = (0..400)
        .map(|i| format!("[^a{i}]: note {i}\n\n"))
        .collect::<String>();
    let words = (0..400)
        .map(|i| format!("[]{{ann-start=a{i}}}w[]{{ann-end=a{i}}}"))
        .collect::<Vec<_>>()
        .join(" ");
    let cases = [
        ("list items", around(&"- item\n".repeat(3000)), None),
        (
            "table rows",
            around(&format!("|h|\n|-|\n{}", "|x|\n".repeat(3000))),
            None,
        ),
        ("one wide row", around(&wide), None),
        ("notes", entry(&format!("{words}\n"), &notes), Some(())),
    ];
    for (name, src, in_notes) in cases {
        let doc = analyse(&src);
        assert!(!doc.has_errors(), "{name}: {:?}", doc.diagnostics);
        let cap = match in_notes {
            // Past the header and body, a quarter into the notes.
            Some(()) => {
                let a = render(&doc, C).expect("renders");
                assert!(a.notes.len() > 16 * SLACK, "{name}: {}", a.notes.len());
                a.header.len() + a.body.len() + a.notes.len() / 4
            }
            None => CAP,
        };
        let (written, whole) = written_at_cap(&doc, cap);
        assert!(whole > cap + 16 * SLACK, "{name}: whole {whole}");
        assert!(
            written > cap && written <= cap + SLACK,
            "{name}: {written} bytes written at a cap of {cap}"
        );
    }
}

/// 04 M9, DEC-24: `render-preview`'s article, written in one buffer, is
/// the article tag around the parts `content.annotated` returns, a line
/// feed between each, as it was when the article joined their lines.
#[test]
fn m9_the_whole_article_is_its_parts() {
    for src in [
        EX1.to_owned(),
        entry("Some *text*.\n\n```sh\nls\n```\n", ""),
        entry(
            "- a []{ann-start=n1}b\n- c\n\n> q[]{ann-end=n1}\n\n|h|\n|-|\n|x|\n",
            "[^n1]: N.\n",
        ),
    ] {
        let doc = analyse(&src);
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        let a = render(&doc, C).expect("renders");
        let mut lines = vec![ARTICLE_OPEN, &a.header, &a.body];
        for part in [&a.notes, &a.citations, &a.bibliography] {
            if !part.is_empty() {
                lines.push(part);
            }
        }
        lines.push("</article>");
        assert_eq!(render_html(&doc, C).expect("renders"), lines.join("\n"));
    }
}

#[test]
fn an20_n_meta_for_worked_example_1() {
    let doc = analyse(EX1);
    let m = page_meta(&doc);
    assert_eq!(m.title, "On margins");
    assert_eq!(
        m.description.as_deref(),
        Some("Why notes belong beside the text")
    );
    assert_eq!(m.image.as_deref(), Some("margin.png"));
    assert_eq!(
        m.image_alt.as_deref(),
        Some("A page with notes in the margin")
    );
    assert_eq!(m.published.as_deref(), Some("2026-12-09"));
    assert_eq!(m.modified, None);
}

#[test]
fn n_meta_description_is_clipped_at_a_word_boundary() {
    let long = "word ".repeat(60);
    assert_eq!(clip("short", 160), "short");
    let c = clip(long.trim_end(), 160);
    assert!(c.ends_with("word\u{2026}"), "{c}");
    assert!(c.chars().count() <= 160);
}

#[test]
fn spec_3_1_entry_without_annotations_renders_plain_html() {
    let doc = analyse(&entry("Some *text*.\n\n```sh\nls\n```\n", ""));
    let a = render(&doc, C).expect("renders");
    let html = render_html(&doc, C).expect("renders");
    assert!(!html.contains("ann-seg"), "{html}");
    assert!(!html.contains("data-ann-in"), "{html}");
    assert!(!html.contains("ann-notes"), "{html}");
    assert_eq!(
        a.body,
        "  <div class=\"entry-body\">\n    <p>Some <em>text</em>.</p>\n    \
         <pre><code>ls\n</code></pre>\n  </div>"
    );
}

#[test]
fn tr6_block_anchor_ids_without_annotations() {
    // As case v29: the id goes on the block element itself.
    let body = body_html(&entry(
        "[]{anchor-block=setup}## Setup\n\n[]{anchor-block=build}```\ncargo build\n```\n\n\
         []{anchor-block=fig}![A cat](cat.png)\n",
        "",
    ));
    assert!(
        body.contains("<h3 id=\"anchor-setup\">Setup</h3>"),
        "{body}"
    );
    assert!(body.contains("<pre id=\"anchor-build\"><code>"), "{body}");
    assert!(
        body.contains("<figure id=\"anchor-fig\"><img src=\"cat.png\" alt=\"A cat\"></figure>"),
        "{body}"
    );
}

#[test]
fn spec_3_2_lists_quotes_and_tables_carry_data_ann_in() {
    let body = body_html(&entry(
        "- one []{ann-start=a}two\n- three[]{ann-end=a}\n\n> quoted\n\n| a | b |\n|:--|--:|\n| c | d |\n",
        "[^a]: A.\n",
    ));
    let want = [
        "    <ul data-ann-in=\"a\">",
        "      <li data-ann-in=\"a\"><span class=\"ann-seg\">one </span><span class=\"ann-seg\" data-ann=\"a\">two</span></li>",
        "      <li data-ann-in=\"a\"><span class=\"ann-seg\" data-ann=\"a\">three</span><sup class=\"ann-mark\">",
        "    <blockquote data-ann-in=\"\">",
        "      <p data-ann-in=\"\"><span class=\"ann-seg\">quoted</span></p>",
        "    </blockquote>",
        "    <table data-ann-in=\"\">",
        "      <thead>",
        "        <tr data-ann-in=\"\">",
        "          <th style=\"text-align: left\" data-ann-in=\"\"><span class=\"ann-seg\">a</span></th>",
        "          <th style=\"text-align: right\" data-ann-in=\"\"><span class=\"ann-seg\">b</span></th>",
        "      <tbody>",
        "          <td style=\"text-align: left\" data-ann-in=\"\"><span class=\"ann-seg\">c</span></td>",
    ];
    for w in want {
        assert!(body.contains(w), "missing {w:?} in\n{body}");
    }
}

#[test]
fn nested_list_and_task_items() {
    let body = body_html(&entry("1. [x] done\n   - inner\n2. [ ] todo\n", ""));
    let want = "    <ol>\n      <li><input type=\"checkbox\" disabled checked>\n        done\n        \
                <ul>\n          <li>inner</li>\n        </ul>\n      </li>\n      \
                <li><input type=\"checkbox\" disabled>todo</li>\n    </ol>";
    assert!(body.contains(want), "{body}");
    let start = body_html(&entry("3. three\n", ""));
    assert!(start.contains("<ol start=\"3\">"), "{start}");
}

#[test]
fn hard_breaks_and_strikethrough_and_autolinks() {
    let body = body_html(&entry(
        "one\\\ntwo  \nthree ~~gone~~ <https://example.org> <me@example.org>\n",
        "",
    ));
    assert!(
        // `<br>` alone: the conformance runner reads it as `\` and a line
        // feed, so a line feed after it would be an extra character.
        body.contains("one<br>two<br>three <del>gone</del> "),
        "{body}"
    );
    assert!(
        body.contains("<a href=\"https://example.org\">https://example.org</a>"),
        "{body}"
    );
    assert!(
        body.contains("<a href=\"mailto:me@example.org\">me@example.org</a>"),
        "{body}"
    );
}

#[test]
fn spec_7_2_transclusion_placeholder_with_cover() {
    // As case v31.
    let body = body_html(&entry(
        "[]{ann-start=a}![](tx:01jfz3k2q8m4v7x9b2c5d8e1f0#margins)[]{ann-end=a}\n",
        "[^a]: A.\n",
    ));
    assert!(
        body.contains(
            "<div class=\"ann-blk\" data-ann-in=\"a\"><div class=\"ann-seg tx\" data-ann=\"a\" \
         data-tx-entry=\"01jfz3k2q8m4v7x9b2c5d8e1f0\" data-tx-anchor=\"margins\"><!-- build adds \
         data-tx-src, data-tx-hash and the fallback copy (TR5) --></div><sup class=\"ann-mark\">"
        ),
        "{body}"
    );
}

const EX3: &str =
    include_str!("../../../../planning/design/annotation_ref/examples/ex3-margins-and-sources.md");

/// An entry with `body`, `notes`, the source `essay2025` and the capture
/// `q1` of case v36, its stored HTML and media items given.
fn excerpt_entry(body: &str, notes: &str, html: &str, media: &str) -> String {
    format!(
        "{}::: references\n[essay2025]\ntype = \"webpage\"\ntitle = \"Thinking in the Margin\"\n\
         :::\n::: excerpts\n[q1]\nref = \"essay2025\"\nsource = \"https://example.org/essay\"\n\
         captured = 2026-12-10T14:03:00Z\nhtml = \'\'\'{html}\'\'\'\n\n[q1.selector.quote]\n\
         exact = \"is where readers think\"\n{media}:::\n",
        entry(body, notes)
    )
}

/// Spec §7.5 markup, §3.1: a stored excerpt is a `figure.ex` holding its
/// `blockquote` and attribution; annotated, a segment in `div.ann-blk`
/// with its cover; plain, with the block anchor's `id`.
#[test]
fn ex1_excerpt_figure_plain_and_annotated() {
    let contents = "<blockquote cite=\"https://example.org/essay\"><p>Hi</p></blockquote>\
                    <figcaption class=\"ex-attr\">Source: <a href=\"https://example.org/essay\
                    #:~:text=is%20where%20readers%20think\">https://example.org/essay</a>, as of \
                    <time datetime=\"2026-12-10\">2026-12-10</time>.</figcaption>";
    let plain = body_html(&excerpt_entry("![](ex:q1)\n", "", "<p>Hi</p>", ""));
    assert!(
        plain.contains(&format!(
            "<figure class=\"ex\" data-ex=\"q1\">{contents}</figure>"
        )),
        "{plain}"
    );
    let anchored = body_html(&excerpt_entry(
        "[]{anchor-block=x}![](ex:q1)\n",
        "",
        "<p>Hi</p>",
        "",
    ));
    assert!(
        anchored.contains("<figure class=\"ex\" id=\"anchor-x\" data-ex=\"q1\"><blockquote"),
        "{anchored}"
    );
    let covered = body_html(&excerpt_entry(
        "Text.\n\n[]{ann-start=a}![](ex:q1)[]{ann-end=a}\n",
        "[^a]: A.\n",
        "<p>Hi</p>",
        "",
    ));
    assert!(
        covered.contains(&format!(
            "<div class=\"ann-blk\" data-ann-in=\"a\"><figure class=\"ann-seg ex\" \
             data-ann=\"a\" data-ex=\"q1\">{contents}</figure><sup class=\"ann-mark\">"
        )),
        "{covered}"
    );
}

/// The `figure` line of the HTML in spec §6.3, worked example 3.
fn spec_example_3_figure() -> &'static str {
    let at = SPEC.find("### 6.3 Example 3").expect("spec §6.3");
    SPEC.get(at..)
        .and_then(|rest| rest.lines().find(|l| l.contains("data-ex=\"q1\"")))
        .expect("the figure line")
        .trim()
}

/// Spec §6.3 (v39): worked example 3's excerpt renders as the spec prints
/// it, link, title and "as of" date included.
#[test]
fn spec_6_3_worked_example_3_excerpt_exactly() {
    let doc = analyse(EX3);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    for style in [CitationStyle::Chicago, CitationStyle::Apa] {
        let html = render_html(&doc, style).expect("renders");
        let line = html
            .lines()
            .find(|l| l.contains("data-ex=\"q1\""))
            .expect("the figure");
        assert_eq!(line.trim(), spec_example_3_figure());
    }
}

/// The values of the attributes that load something, in `html` as a
/// browser parses it.
fn loading_attributes(html: &str) -> Vec<String> {
    crate::sanitize::outline(
        html,
        &crate::sanitize::Profile::Module {
            custom_elements: &[],
        },
    )
    .expect("parses")
    .into_iter()
    .filter_map(|line| {
        let mut words = line.splitn(4, ' ');
        let (_, kind, name, value) = (words.next()?, words.next()?, words.next()?, words.next()?);
        (kind == "attr" && matches!(name, "src" | "srcset" | "poster" | "data"))
            .then(|| value.to_owned())
    })
    .collect()
}

/// T8.6, EX4, spec §7.5 "Media" (v36): a rendered excerpt never loads
/// anything from its source's host, however the stored HTML writes its
/// media. Each capture either renders with local media only or is refused
/// (E-EX-UNSAFE, E-EX-MEDIA).
#[test]
fn t8_6_excerpts_never_hotlink() {
    let items = "\n[[q1.media]]\nsrc = \"https://example.org/fig1.png\"\nchoice = \"copy\"\n\
                 file = \"q1-fig1.png\"\n\n[[q1.media]]\nsrc = \"https://example.org/ad.png\"\n\
                 choice = \"omit\"\n";
    let mut rendered = 0;
    for html in [
        "<p>The margin.</p><img src=\"https://example.org/fig1.png\" alt=\"A margin\"><img \
         src=\"https://example.org/ad.png\" alt=\"Ad\">",
        "<IMG SRC=\"https://example.org/fig1.png\"><img src=https://example.org/ad.png>",
        "<image src='https://example.org/fig1.png'>",
        "<img src=\"https://example.org/fig1.png\" src=\"https://example.org/other.png\">",
        "<img src=\"https&#58;//example.org/fig1.png\">",
        "<img src=\" https://example.org/fig1.png\">",
        "<video src=\"https://example.org/ad.png\" poster=\"https://example.org/p.png\"></video>",
        "<video><source src=\"https://example.org/fig1.png\"><track \
         src=\"https://example.org/t.vtt\"></video>",
        "<img src=\"https://example.org/fig1.png\" srcset=\"https://example.org/f2.png 2x\">",
        "<picture><source srcset=\"https://example.org/f.webp\"><img \
         src=\"https://example.org/fig1.png\"></picture>",
        "<object data=\"https://example.org/x.svg\"></object>",
        "<embed src=\"https://example.org/x.svg\">",
        "<iframe src=\"https://example.org/\"></iframe>",
        "<input type=\"image\" src=\"https://example.org/fig1.png\">",
        "<p style=\"background: url(https://example.org/x.png)\">x</p>",
        "<svg><image href=\"https://example.org/x.png\"></image></svg>",
        "<link rel=\"stylesheet\" href=\"https://example.org/x.css\">",
        "<img srcset=\"https://example.org/f.png\">",
        "<img src=\"//example.org/x.png\">",
        "<a href=\"https://example.org/page\"><img src=\"https://example.org/ad.png\" alt=\"\"></a>",
    ] {
        let src = excerpt_entry("![](ex:q1)\n", "", html, items);
        let doc = analyse(&src);
        if doc.has_errors() {
            let codes: Vec<&str> = doc.diagnostics.iter().map(|d| d.code.as_str()).collect();
            assert!(
                codes == ["E-EX-UNSAFE", "W-REF-UNUSED"] || codes == ["E-EX-MEDIA", "W-REF-UNUSED"],
                "{html}: {codes:?}"
            );
            continue;
        }
        rendered += 1;
        let page = render_html(&doc, C).expect("renders");
        for value in loading_attributes(&page) {
            assert!(!value.contains("example.org"), "{html}: {value}");
        }
    }
    assert!(rendered >= 5, "{rendered}");
}

#[test]
fn spec_3_2_excerpt_is_cut_to_five_and_five_words() {
    let words: Vec<String> = (1..=14).map(|i| format!("w{i}")).collect();
    let doc = analyse(&entry(
        &format!("[]{{ann-start=a}}{}[]{{ann-end=a}}\n", words.join(" ")),
        "[^a]: A.\n",
    ));
    assert_eq!(
        excerpt(&doc, "a"),
        "w1 w2 w3 w4 w5 \u{2026} w10 w11 w12 w13 w14"
    );
}

#[test]
fn html_escaping_matches_the_checker() {
    assert_eq!(
        esc("<a href='x'>&\"</a>"),
        "&lt;a href=&#x27;x&#x27;&gt;&amp;&quot;&lt;/a&gt;"
    );
}

/// The excerpt as spec §3.2 defines it, from the span's whole plain text.
fn excerpt_whole(doc: &Doc, id: &str) -> String {
    let span = &doc.ann[id];
    let p = doc.part(span.part).expect("part");
    let text = plain_text(&p.md, p.clean(), span.gs..span.ge);
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() <= 12 {
        return words.join(" ");
    }
    format!(
        "{} \u{2026} {}",
        words[..5].join(" "),
        words[words.len() - 5..].join(" ")
    )
}

#[test]
fn m9_windowed_excerpt_equals_the_whole_text_excerpt() {
    // Long spans of mixed content, and words longer than the first window.
    let long_word = "x".repeat(700);
    let para = "Some *em* text with `code` and $x^2$ over [a link](https://example.org) here.";
    let bodies = [
        format!(
            "[]{{ann-start=a}}{}[]{{ann-end=a}}",
            vec![para; 40].join("\n\n")
        ),
        format!(
            "[]{{ann-start=a}}{long_word} {long_word} one two three four five six seven \
             eight nine ten eleven {long_word}[]{{ann-end=a}}"
        ),
        format!(
            "[]{{ann-start=a}}- {}\n- tail words here[]{{ann-end=a}}",
            vec!["w"; 600].join(" ")
        ),
        format!("[]{{ann-start=a}}{long_word}{long_word}[]{{ann-end=a}}"),
        format!(
            "[]{{ann-start=a}}{}[]{{ann-end=a}}",
            vec!["ab"; 130].join(" ")
        ),
    ];
    for body in bodies {
        let doc = analyse(&entry(&format!("{body}\n"), "[^a]: A.\n"));
        assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
        assert_eq!(excerpt(&doc, "a"), excerpt_whole(&doc, "a"));
    }
}
