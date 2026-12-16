//! The `excerpts` part (spec §7.5; EX1–EX6; plan D5, D6). The conformance
//! suite runs cases v36, v37, v39 and e41–e45; these pin the rules the
//! cases don't reach.

use super::*;
use crate::annotate::analyse;

/// A capture as cases v36 and e42–e45 write it, with `html` and the
/// lines after `[q1.document]` (media items) to fill in.
fn capture_toml(html: &str, extra: &str) -> String {
    format!(
        "[q1]\nref = \"essay2025\"\nsource = \"https://example.org/essay\"\n\
         captured = 2026-12-10T14:03:00Z\n\
         archive = \"https://web.archive.org/web/20261210140300/https://example.org/essay\"\n\
         html = '''{html}'''\n\n\
         [q1.selector.quote]\nexact = \"is where readers think\"\nprefix = \"The margin \"\n\
         suffix = \".\"\n\n\
         [q1.document]\ntitle = \"Thinking in the Margin\"\n{extra}"
    )
}

const V36_HTML: &str = "<p>The margin is where readers think.</p><img \
                        src=\"https://example.org/fig1.png\" alt=\"A margin\"><img \
                        src=\"https://example.org/ad.png\" alt=\"Ad\">";
const V36_MEDIA: &str = "\n[[q1.media]]\nsrc = \"https://example.org/fig1.png\"\n\
                         choice = \"copy\"\nfile = \"q1-fig1.png\"\n\n[[q1.media]]\n\
                         src = \"https://example.org/ad.png\"\nchoice = \"omit\"\n";

fn codes(ds: &[Diagnostic]) -> Vec<&str> {
    ds.iter().map(|d| d.code.as_str()).collect()
}

/// The capture `q1`, which must be valid.
fn valid(toml: &str) -> Capture {
    let (caps, ds) = Captures::from_toml(toml);
    assert!(ds.is_empty(), "{toml}\n{ds:?}");
    caps.get("q1").cloned().expect("q1")
}

/// The one diagnostic `q1` gets, which must have `code`; `q1` then counts
/// as defined but isn't valid.
fn refused(toml: &str, code: &str) -> Diagnostic {
    let (caps, ds) = Captures::from_toml(toml);
    assert_eq!(codes(&ds), [code], "{toml}\n{ds:?}");
    assert!(caps.defines("q1") && caps.get("q1").is_none(), "{toml}");
    ds.into_iter().next().expect("one")
}

/// Spec §7.5 (v36): the fields read, and the stored HTML's media handled.
#[test]
fn ex6_capture_fields_read() {
    let c = valid(&capture_toml(V36_HTML, V36_MEDIA));
    assert_eq!(c.reference, "essay2025");
    assert_eq!(c.source, "https://example.org/essay");
    assert_eq!(c.as_of, "2026-12-10");
    assert_eq!(c.title.as_deref(), Some("Thinking in the Margin"));
    assert_eq!(c.copies().collect::<Vec<_>>(), ["q1-fig1.png"]);
    assert_eq!(
        c.html,
        "<p>The margin is where readers think.</p><img src=\"q1-fig1.png\" alt=\"A margin\">\
         <span class=\"ex-omitted\">[Ad: not copied]</span>"
    );
}

/// E-EX-SYNTAX (spec §2, e45): invalid TOML, a bad ID, a missing or
/// wrongly typed field, a bad media item; one diagnostic per capture.
#[test]
fn e_ex_syntax_cases() {
    let (_, ds) = Captures::from_toml("[q1\n");
    assert_eq!(codes(&ds), [E_EX_SYNTAX]);
    let (caps, ds) = Captures::from_toml("[Q1]\nref = \"x\"\n");
    assert_eq!(codes(&ds), [E_EX_SYNTAX]);
    assert!(caps.defines("Q1"));
    let (_, ds) = Captures::from_toml("q1 = 3\n");
    assert_eq!(codes(&ds), [E_EX_SYNTAX]);
    let base = capture_toml("<p>Hi</p>", "");
    for (from, to) in [
        // Required fields (e45: no `captured`).
        ("captured = 2026-12-10T14:03:00Z\n", ""),
        ("ref = \"essay2025\"\n", ""),
        ("source = \"https://example.org/essay\"\n", ""),
        ("html = '''<p>Hi</p>'''\n", ""),
        ("exact = \"is where readers think\"\n", ""),
        ("ref = \"essay2025\"\n", "ref = 3\n"),
        // `source` is an http(s) URL.
        (
            "source = \"https://example.org/essay\"",
            "source = \"ftp://example.org/essay\"",
        ),
        (
            "source = \"https://example.org/essay\"",
            "source = \"javascript:alert(1)\"",
        ),
        (
            "source = \"https://example.org/essay\"",
            "source = \"https://\"",
        ),
        (
            "source = \"https://example.org/essay\"",
            "source = \"https://example.org/a b\"",
        ),
        // `captured` is a date-time or a date, not a time or a string.
        (
            "captured = 2026-12-10T14:03:00Z",
            "captured = \"2026-12-10T14:03:00Z\"",
        ),
        ("captured = 2026-12-10T14:03:00Z", "captured = 14:03:00"),
        // A blank quote can't make a link.
        ("exact = \"is where readers think\"", "exact = \" \""),
        // Optional fields render-core shows have their types.
        ("prefix = \"The margin \"", "prefix = 1"),
        ("suffix = \".\"", "suffix = [\".\"]"),
        (
            "archive = \"https://web.archive.org/web/20261210140300/https://example.org/essay\"",
            "archive = \"javascript:alert(1)\"",
        ),
        (
            "title = \"Thinking in the Margin\"",
            "title = {text = \"x\"}",
        ),
    ] {
        assert!(base.contains(from), "{from}");
        let src = base.replacen(from, to, 1);
        refused(&src, E_EX_SYNTAX);
    }
    // `document` and `selector` must be tables.
    refused(
        &base
            .replace("[q1.document]\ntitle = \"Thinking in the Margin\"\n", "")
            .replace("html =", "document = 3\nhtml ="),
        E_EX_SYNTAX,
    );
    for media in [
        "media = 3\n",
        "media = [3]\n",
        "media = [{choice = \"omit\"}]\n",
        "media = [{src = \"a\", choice = \"keep\"}]\n",
        "media = [{src = \"a\", choice = \"copy\"}]\n",
        "media = [{src = \"a\", choice = \"omit\"}, {src = \"a\", choice = \"omit\"}]\n",
    ] {
        let src = capture_toml("<p>Hi</p>", "").replace("html =", &format!("{media}html ="));
        refused(&src, E_EX_SYNTAX);
    }
    // Two bad captures, two diagnostics; a good one beside them is kept.
    let two = format!(
        "{}\n[q2]\nref = \"x\"\n\n[q3]\nref = \"x\"\n",
        capture_toml("<p>Hi</p>", "")
    );
    let (caps, ds) = Captures::from_toml(&two);
    assert_eq!(codes(&ds), [E_EX_SYNTAX, E_EX_SYNTAX]);
    assert!(caps.get("q1").is_some() && caps.defines("q2") && caps.defines("q3"));
}

/// Plan D5: a `copy` item's `file` is a plain relative path; anything else
/// is E-EX-SYNTAX.
#[test]
fn d5_media_file_is_a_plain_relative_path() {
    for ok in [
        "q1-fig1.png",
        "media/q1.png",
        "bild-\u{e4}.png",
        "a b.png",
        "q1.fig.1.webp",
    ] {
        assert_eq!(media::is_plain_file(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "https://example.org/fig1.png",
        "data:image/png;base64,AAAA",
        "a:b.png",
        "/abs.png",
        "//example.org/x.png",
        "../up.png",
        "a/../b.png",
        "./a.png",
        "a//b.png",
        "a\\b.png",
        "\\\\server\\x.png",
        "a#b.png",
        "a%2e%2e/b.png",
        "a?b.png",
        "a\nb.png",
        ".git/x.png",
    ] {
        assert!(media::is_plain_file(bad).is_err(), "{bad:?}");
        let item = format!(
            "\n[[q1.media]]\nsrc = \"https://example.org/fig1.png\"\nchoice = \"copy\"\n\
             file = {}\n",
            toml::Value::String(bad.to_owned())
        );
        refused(
            &capture_toml(
                "<img src=\"https://example.org/fig1.png\" alt=\"x\">",
                &item,
            ),
            E_EX_SYNTAX,
        );
    }
}

/// E-EX-MEDIA (spec §2, e42): every `img`, `video`, `audio` and `source`
/// with a `src` needs a media item, however the tag is written.
#[test]
fn e_ex_media_cases() {
    for html in [
        "<img src=\"https://example.org/a.png\" alt=\"A\">",
        "<IMG SRC=\"https://example.org/a.png\">",
        "<img alt=x src='https://example.org/a.png'>",
        "<img src=https://example.org/a.png>",
        "<img/src=\"https://example.org/a.png\">",
        "<image src=\"https://example.org/a.png\">",
        "<video src=\"https://example.org/a.mp4\" controls></video>",
        "<audio src=\"https://example.org/a.ogg\"></audio>",
        "<video controls><source src=\"https://example.org/a.mp4\" type=\"video/mp4\"></video>",
        "<p>a</p><img src=\"https://example.org/b.png\" alt=\"b\">",
    ] {
        let d = refused(&capture_toml(html, ""), E_EX_MEDIA);
        assert!(d.message.contains("https://example.org/"), "{}", d.message);
    }
    // One item, two elements: the second still needs one.
    let one = "\n[[q1.media]]\nsrc = \"https://example.org/a.png\"\nchoice = \"omit\"\n";
    refused(
        &capture_toml(
            "<img src=\"https://example.org/a.png\"><img src=\"https://example.org/b.png\">",
            one,
        ),
        E_EX_MEDIA,
    );
    // An `img` without `src`, or `<img` inside an attribute or a comment,
    // needs nothing.
    for html in [
        "<img alt=\"no source\">",
        "<a href=\"https://example.org/\" title=\"<img src=x>\">link</a>",
    ] {
        valid(&capture_toml(html, ""));
    }
    // A media `src` matches as a browser reads the attribute (`&amp;`), or
    // as written.
    let amp = "\n[[q1.media]]\nsrc = \"https://example.org/i?w=2&h=1\"\nchoice = \"copy\"\n\
               file = \"i.png\"\n";
    let c = valid(&capture_toml(
        "<img src=\"https://example.org/i?w=2&amp;h=1\" alt=\"i\">",
        amp,
    ));
    assert_eq!(c.html, "<img src=\"i.png\" alt=\"i\">");
}

/// E-EX-UNSAFE, plan D6 (e43): the stored HTML fails `assert_policy` with
/// the excerpt profile, and the diagnostic carries the policy's message.
/// It is judged before E-EX-MEDIA, with unchosen media as omitted.
#[test]
fn e_ex_unsafe_cases() {
    let d = refused(
        &capture_toml("<p onclick=\"steal()\">Hi</p><script>x()</script>", ""),
        E_EX_UNSAFE,
    );
    assert!(d.message.starts_with("excerpt 'q1': "), "{}", d.message);
    assert!(d.message.contains("onclick"), "{}", d.message);
    for html in [
        "<script>x()</script>",
        "<p style=\"color: red\">Hi</p>",
        "<a href=\"javascript:alert(1)\">x</a>",
        "<iframe src=\"https://example.org/\"></iframe>",
        "<!-- a comment --><p>Hi</p>",
        "<p id=\"x\">Hi</p>",
        "<p class=\"ann-seg\">Hi</p>",
        "<p data-ann=\"a\">Hi</p>",
        "<svg><circle r=\"1\"></circle></svg>",
        // Media the items don't cover must already be local (T8.6).
        "<img src=\"a.png\" srcset=\"https://example.org/a2.png 2x\">",
        "<video src=\"a.mp4\" poster=\"https://example.org/p.png\"></video>",
        "<picture><source srcset=\"https://example.org/a.webp\"><img src=\"a.png\"></picture>",
        "<object data=\"https://example.org/x.swf\"></object>",
        // Unsafe and unchosen: unsafe first.
        "<img src=\"https://example.org/a.png\"><script>x()</script>",
    ] {
        let items = "\n[[q1.media]]\nsrc = \"a.png\"\nchoice = \"copy\"\nfile = \"a.png\"\n\n\
                     [[q1.media]]\nsrc = \"a.mp4\"\nchoice = \"copy\"\nfile = \"a.mp4\"\n";
        refused(&capture_toml(html, items), E_EX_UNSAFE);
    }
}

/// Spec §7.5 "Media": `copy` points `src` at the local file (escaped),
/// `omit` replaces the start tag with `[ALT: not copied]`, `media` without
/// an `alt`.
#[test]
fn ex4_media_copy_and_omit() {
    let items = "\n[[q1.media]]\nsrc = \"https://example.org/v.mp4\"\nchoice = \"omit\"\n\n\
                 [[q1.media]]\nsrc = \"https://example.org/a.png\"\nchoice = \"copy\"\n\
                 file = \"m/a&b.png\"\n\n\
                 [[q1.media]]\nsrc = \"https://example.org/c.png\"\nchoice = \"omit\"\n";
    let c = valid(&capture_toml(
        "<video src=\"https://example.org/v.mp4\" controls>Fallback</video><img \
         alt=\"A &amp; B\" src=\"https://example.org/a.png\"><img \
         src='https://example.org/c.png' alt=\"C &lt;1&gt;\">",
        items,
    ));
    assert_eq!(
        c.html,
        "<span class=\"ex-omitted\">[media: not copied]</span>Fallback<img alt=\"A &amp; B\" \
         src=\"m/a&amp;b.png\"><span class=\"ex-omitted\">[C &lt;1&gt;: not copied]</span>"
    );
    assert_eq!(c.copies().collect::<Vec<_>>(), ["m/a&b.png"]);
    // The omitted span as the checker writes it.
    assert_eq!(
        media::omitted(Some("Ad")),
        "<span class=\"ex-omitted\">[Ad: not copied]</span>"
    );
    assert_eq!(
        media::omitted(None),
        "<span class=\"ex-omitted\">[media: not copied]</span>"
    );
}

/// EX2, spec §7.5 "Link": the source without its fragment, then
/// `#:~:text=[prefix-,]exact[,-suffix]`, each part trimmed and
/// percent-encoded, `-`, `,` and `&` included (the checker's
/// `text_fragment_link`).
#[test]
fn ex2_text_fragment_link_encoding() {
    let q = |exact: &str, prefix: &str, suffix: &str| Quote {
        exact: exact.to_owned(),
        prefix: prefix.to_owned(),
        suffix: suffix.to_owned(),
    };
    let link = |source: &str, quote: Quote| text_fragment_link(source, &quote);
    // The spec's example (v36, v39).
    assert_eq!(
        link(
            "https://example.org/essay",
            q("is where readers think", "The margin ", ".")
        ),
        "https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-."
    );
    // `-`, `,`, `&`, spaces and non-ASCII are encoded; `_ . ~` stay.
    assert_eq!(
        link(
            "https://example.org/a?x=1&y=2#old",
            q(" well-known, safe & sound ", "", "")
        ),
        "https://example.org/a?x=1&y=2#:~:text=well%2Dknown%2C%20safe%20%26%20sound"
    );
    assert_eq!(
        link(
            "https://example.org/",
            q("caf\u{e9} na\u{ef}ve_1.0~", "", "")
        ),
        "https://example.org/#:~:text=caf%C3%A9%20na%C3%AFve_1.0~"
    );
    // An empty or blank prefix or suffix is left out; `#`, `:` and `/`
    // are encoded.
    assert_eq!(
        link("https://example.org/", q("x", "  ", "a#b:c/d")),
        "https://example.org/#:~:text=x,-a%23b%3Ac%2Fd"
    );
    assert_eq!(
        link("https://example.org/", q("x", "-", "")),
        "https://example.org/#:~:text=%2D-,x"
    );
    // Trimming is Python's `strip()`: Unicode spaces too.
    assert_eq!(
        link("https://example.org/", q("\u{a0}x\u{3000}", "", "")),
        "https://example.org/#:~:text=x"
    );
}

/// EX3, spec §7.5 "As of": the UTC date of `captured`.
#[test]
fn ex3_as_of_is_the_utc_date() {
    let as_of = |v: &str| {
        let t: toml::Table = toml::from_str(&format!("v = {v}")).expect("toml");
        t.get("v")
            .and_then(toml::Value::as_datetime)
            .and_then(utc_date)
    };
    for (v, want) in [
        ("2026-12-10T14:03:00Z", "2026-12-10"),
        ("2026-12-10", "2026-12-10"),
        ("2026-12-10T23:30:00", "2026-12-10"),
        ("2026-12-10T23:30:00-05:00", "2026-12-11"),
        ("2026-12-10T01:00:00+02:00", "2026-12-09"),
        ("2026-12-31T22:00:00-03:00", "2027-01-01"),
        ("2026-01-01T00:59:00+01:00", "2025-12-31"),
        ("2024-03-01T00:00:00+00:01", "2024-02-29"),
        ("2023-03-01T00:00:00+00:01", "2023-02-28"),
        ("2026-04-30T23:00:00-01:00", "2026-05-01"),
        ("2026-12-10T14:03:00.5+00:00", "2026-12-10"),
    ] {
        assert_eq!(as_of(v).as_deref(), Some(want), "{v}");
    }
    assert_eq!(as_of("14:03:00"), None);
}

/// Spec §6.3, §7.5 markup: the figure's contents of worked example 3, as
/// the spec prints them; the archive link when there is one; the URL when
/// there is no title.
#[test]
fn ex2_figure_contents_as_the_spec_prints() {
    let ex3 = include_str!(
        "../../../../planning/design/annotation_ref/examples/ex3-margins-and-sources.md"
    );
    let doc = analyse(ex3);
    assert!(!doc.has_errors(), "{:?}", doc.diagnostics);
    let c = doc.captures.get("q1").expect("q1");
    assert_eq!(
        c.contents(),
        "<blockquote cite=\"https://example.org/essay\"><p>The margin is where readers \
         think.</p></blockquote><figcaption class=\"ex-attr\">Source: <a \
         href=\"https://example.org/essay#:~:text=The%20margin-,is%20where%20readers%20think,-.\
         \">Thinking in the Margin</a>, as of <time datetime=\"2026-12-10\">2026-12-10</time>.\
         </figcaption>"
    );
    let c = valid(&capture_toml(V36_HTML, V36_MEDIA));
    assert!(c.contents().contains(
        "</a> (<a href=\"https://web.archive.org/web/20261210140300/https://example.org/essay\">\
         archived copy</a>), as of"
    ));
    let untitled = valid(
        &capture_toml("<p>x</p>", "")
            .replace("title = \"Thinking in the Margin\"\n", "")
            .replace(
                "\"https://example.org/essay\"",
                "\"https://example.org/essay?a=1&b=2#top\"",
            ),
    );
    assert!(
        untitled.contents().contains(
            "<a href=\"https://example.org/essay?a=1&amp;b=2#:~:text=The%20margin-,is%20where\
             %20readers%20think,-.\">https://example.org/essay?a=1&amp;b=2#top</a>"
        ),
        "{}",
        untitled.contents()
    );
    // The contents pass the excerpt profile as they are (plan D5).
    for c in [&c, &untitled] {
        assert_eq!(
            sanitize::assert_policy(c.contents(), &Profile::Excerpt),
            Ok(())
        );
    }
}

fn entry(body: &str, refs: bool, excerpts: &str) -> String {
    let refs = if refs {
        "::: references\n[essay2025]\ntype = \"webpage\"\ntitle = \"Thinking in the Margin\"\n:::\n"
    } else {
        ""
    };
    let ex = if excerpts.is_empty() {
        String::new()
    } else {
        format!("::: excerpts\n{excerpts}:::\n")
    };
    format!(
        "+++\nformat = \"blog-entry/1\"\n+++\n::: title\nT\n:::\n::: body\n{body}:::\n{refs}{ex}"
    )
}

fn doc_codes(src: &str) -> Vec<String> {
    analyse(src)
        .diagnostics
        .iter()
        .map(|d| d.code.clone())
        .collect()
}

/// Spec §7.5 "Placement", §2 (e41, e44, v36, v37): E-EX-MISSING for an
/// unknown ID, E-EMBED-INLINE beside other content, W-EX-UNUSED for a
/// capture not placed; the capture's `ref` must be a reference
/// (E-REF-MISSING) and counts as its use (W-REF-UNUSED).
#[test]
fn ex1_placement_and_sources() {
    let q1 = capture_toml("<p>Hi</p>", "");
    assert!(doc_codes(&entry("![](ex:q1)\n", true, &q1)).is_empty());
    assert_eq!(
        doc_codes(&entry("![](ex:nope)\n", false, "")),
        ["E-EX-MISSING"]
    );
    assert_eq!(
        doc_codes(&entry("See ![](ex:q1) here.\n", true, &q1)),
        ["E-EMBED-INLINE"]
    );
    assert_eq!(
        doc_codes(&entry("Nothing placed.\n", true, &q1)),
        [W_EX_UNUSED]
    );
    assert_eq!(
        doc_codes(&entry("![](ex:q1)\n", false, &q1)),
        ["E-REF-MISSING"]
    );
    assert_eq!(
        doc_codes(&entry("No excerpt.\n", true, "")),
        ["W-REF-UNUSED"]
    );
    // A refused capture is still defined: no E-EX-MISSING beside its own
    // error, and its `ref` isn't checked.
    let bad = capture_toml("<script>x()</script>", "").replace("essay2025", "nobody");
    assert_eq!(
        doc_codes(&entry("![](ex:q1)\n", true, &bad)),
        [E_EX_UNSAFE, "W-REF-UNUSED"]
    );
    let d = analyse(&entry("![](ex:nope)\n", false, ""));
    assert_eq!(d.diagnostics[0].part.as_deref(), Some("body"));
    assert!(d.diagnostics[0].range.is_some());
}

/// 04 M12(a) (phase 10 security review): only the `copy` files the stored
/// HTML uses are the capture's files; a `copy` item no element uses
/// names a file the page doesn't show, so it isn't published.
#[test]
fn m12_unused_copy_item_names_no_file() {
    let extra = format!(
        "{V36_MEDIA}\n[[q1.media]]\nsrc = \"https://example.org/old.png\"\n\
         choice = \"copy\"\nfile = \"private.jpg\"\n"
    );
    let c = valid(&capture_toml(V36_HTML, &extra));
    assert_eq!(c.copies().collect::<Vec<_>>(), ["q1-fig1.png"]);
}

/// 04 M9, DEC-24 (phase 10 security review): the site index reads a
/// capture's files without the sanitizer passes; rendering and the editor
/// still refuse unsafe HTML (E-EX-UNSAFE).
#[test]
fn m9_index_checks_skip_the_html() {
    let html = format!("{V36_HTML}<script>x()</script>");
    let toml = capture_toml(&html, V36_MEDIA);
    let (_, ds) = Captures::from_toml(&toml);
    assert_eq!(codes(&ds), [E_EX_UNSAFE]);
    let (caps, ds) = Captures::read(&toml, Checks::Index);
    assert!(ds.is_empty(), "{ds:?}");
    let c = caps.get("q1").expect("q1");
    assert_eq!(c.copies().collect::<Vec<_>>(), ["q1-fig1.png"]);
    assert!(c.contents().is_empty() && c.html.is_empty());
}
