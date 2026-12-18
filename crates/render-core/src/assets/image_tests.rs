//! Picture and video attributes (R7, DEC-15; phase 13): render-core's own
//! pictures carry their size, and assembly adds lazy loading, fills sizes
//! it knows and warns about the rest.

use model::Diagnostic;

use super::tests::{call, files, kid_entry, site_with};
use crate::assemble::{Assembled, Resource, W_IMG_SIZE, W_VIDEO_SIZE};
use crate::sanitize::{self, Profile};
use crate::{Output, Page, RenderCore};

fn assemble(rc: &RenderCore, id: &str, main: &str) -> Assembled {
    let out = Output {
        page: Some(Page {
            main: main.to_owned(),
            ..Page::default()
        }),
        aux_files: Vec::new(),
    };
    let tx = Resource {
        key: "rt:tx-refresh".to_owned(),
        path: "shared/rt/tx-refresh.js".to_owned(),
    };
    let a = rc.assemble_page(id, &out, &[tx]);
    assert!(a.is_ok(), "{a:?}");
    a.unwrap_or_else(|_| unreachable!())
}

fn main_of(html: &str) -> &str {
    let start = html.find("<main>").map_or(0, |i| i + "<main>".len());
    let end = html.find("</main>").unwrap_or(html.len());
    html.get(start..end).unwrap_or_default()
}

fn warning_codes(a: &Assembled) -> Vec<&str> {
    a.warnings.iter().map(|d| d.code.as_str()).collect()
}

fn site() -> RenderCore {
    site_with(
        "publish",
        files(),
        &[kid_entry(
            "p",
            "A ![t](img/fig.png) title",
            "",
            "![b](fig.png)\n\nText ![i](a%20b.png) and ![far](https://example.org/x.png) \
             and ![none](gone.png).",
        )],
    )
}

/// R7, DEC-15: render-core's figure and inline pictures carry `width` and
/// `height` when their file is the entry's medium with a size; a URL, a
/// missing file and a file without metadata don't.
#[test]
fn r7_preview_pictures_carry_their_size() {
    let mut rc = site();
    let out = rc.render_preview("p").expect("rendered");
    let html = out.page.map(|p| p.main).unwrap_or_default();
    for img in [
        "<img src=\"img/fig.png\" alt=\"t\" width=\"640\" height=\"480\">",
        "<img src=\"fig.png\" alt=\"b\" width=\"640\" height=\"480\">",
        "<img src=\"a%20b.png\" alt=\"i\" width=\"640\" height=\"480\">",
        "<img src=\"https://example.org/x.png\" alt=\"far\">",
        "<img src=\"gone.png\" alt=\"none\">",
    ] {
        assert!(html.contains(img), "{img}\n{html}");
    }
}

/// R7: `content.annotated` sizes pictures against the caller's instance;
/// without a call it can't know whose media they are.
#[test]
fn r7_annotated_pictures_sized_for_the_callers_instance() {
    let mut rc = site();
    let parts = vec![
        ("title".to_owned(), "T".to_owned()),
        ("body".to_owned(), "![b](fig.png)".to_owned()),
    ];
    let outside = rc.annotated(&parts, None).expect("rendered");
    assert!(
        outside.body.contains("<img src=\"fig.png\" alt=\"b\">"),
        "{}",
        outside.body
    );
    call(&mut rc, "t.kid", Some("p"));
    let inside = rc.annotated(&parts, None).expect("rendered");
    assert!(
        inside
            .body
            .contains("<img src=\"fig.png\" alt=\"b\" width=\"640\" height=\"480\">"),
        "{}",
        inside.body
    );
    // The root entry's folder is `_source/`: the blog's files aren't its.
    rc.exit_call();
    call(&mut rc, "t.root", Some("home"));
    let root = rc.annotated(&parts, None).expect("rendered");
    assert!(
        root.body.contains("<img src=\"fig.png\" alt=\"b\">"),
        "{}",
        root.body
    );
}

/// R7, DEC-15: every picture in `main` but the first loads lazily, unless
/// the module chose its `loading`.
#[test]
fn r7_first_main_image_not_lazy() {
    let rc = site();
    let a = assemble(
        &rc,
        "p",
        "<p><img src=\"fig.png\" alt=\"1\"></p><div><img src=\"fig.png\" alt=\"2\">\
         <img src=\"fig.png\" alt=\"3\" loading=\"eager\"></div>\
         <svg><image href=\"x.png\"></image></svg><img src=\"fig.png\" alt=\"4\">",
    );
    let main = main_of(&a.html);
    assert!(
        main.contains("<img src=\"fig.png\" alt=\"1\" width=\"640\" height=\"480\">"),
        "{main}"
    );
    assert!(
        main.contains(
            "<img src=\"fig.png\" alt=\"2\" loading=\"lazy\" width=\"640\" height=\"480\">"
        ),
        "{main}"
    );
    assert!(main.contains("alt=\"3\" loading=\"eager\""), "{main}");
    assert!(main.contains("alt=\"4\" loading=\"lazy\""), "{main}");
    assert_eq!(main.matches("loading=\"lazy\"").count(), 2, "{main}");
}

/// R7, DEC-15: assembly fills `width` and `height` for a picture whose
/// file it knows (the entry's medium, or a module asset of the entry's
/// chain at its locked version) and leaves the module's own values.
#[test]
fn r7_dimensions_filled() {
    let rc = site();
    let a = assemble(
        &rc,
        "p",
        "<img src=\"img/fig.png\" alt=\"m\">\
         <img src=\"../../shared/m/t.root/1.2.0/icons/rss.svg\" alt=\"inherited\">\
         <img src=\"../../shared/m/t.kid/0.3.1/kid%20only.png\" alt=\"own\">\
         <img src=\"../../shared/m/t.root/9.9.9/icons/rss.svg\" alt=\"other version\">\
         <img src=\"fig.png\" alt=\"set\" width=\"10\" height=\"20\">\
         <img src=\"fig.png\" alt=\"half\" width=\"10\">",
    );
    let main = main_of(&a.html);
    for img in [
        "alt=\"m\" width=\"640\" height=\"480\"",
        "alt=\"inherited\" loading=\"lazy\" width=\"16\" height=\"16\"",
        "alt=\"own\" loading=\"lazy\" width=\"3\" height=\"3\"",
        "alt=\"other version\" loading=\"lazy\">",
        "alt=\"set\" width=\"10\" height=\"20\" loading=\"lazy\">",
        "alt=\"half\" width=\"10\" loading=\"lazy\">",
    ] {
        assert!(main.contains(img), "{img}\n{main}");
    }
    assert_eq!(warning_codes(&a), [W_IMG_SIZE, W_IMG_SIZE]);
    // The page still meets the policy (04 M6, step 7).
    assert!(
        sanitize::assert_policy(
            main,
            &Profile::Module {
                custom_elements: &[]
            }
        )
        .is_ok(),
        "{main}"
    );
}

/// R7, DEC-15: a picture or video still without both sizes is W-IMG-SIZE
/// or W-VIDEO-SIZE, naming its `src` and the entry; past ten of a kind the
/// rest are counted in one warning.
#[test]
fn r7_unsized_pictures_and_videos_warn() {
    let rc = site();
    let a = assemble(
        &rc,
        "p",
        "<img src=\"https://example.org/x.png\" alt=\"\">\
         <video src=\"clip.mp4\" controls></video>\
         <video src=\"clip.mp4\" width=\"1920\" height=\"1080\" controls></video>",
    );
    assert_eq!(warning_codes(&a), [W_IMG_SIZE, W_VIDEO_SIZE]);
    let d: &Diagnostic = &a.warnings[0];
    assert!(
        d.message.contains("\"https://example.org/x.png\""),
        "{}",
        d.message
    );
    assert_eq!(d.entry.as_ref().map(|e| e.as_str()), Some("p"));
    assert!(a.warnings[1].message.contains("\"clip.mp4\""));

    let many = "<img src=\"x.png\" alt=\"\">".repeat(13);
    let a = assemble(&rc, "p", &many);
    assert_eq!(a.warnings.len(), 11, "{:?}", a.warnings);
    assert!(
        a.warnings[10].message.starts_with("3 more pictures"),
        "{}",
        a.warnings[10].message
    );
}

/// 04 M12(a), phase 13 decision E: a picture inside a transclusion copy
/// points at the source page; assembly never sizes it against the
/// embedding entry's folder, even when a file there has its name.
#[test]
fn m12_copy_pictures_not_sized_against_the_embedding_entry() {
    let rc = site();
    let a = assemble(
        &rc,
        "p",
        "<div class=\"tx\" data-tx-entry=\"a\" data-tx-anchor=\"x\" data-tx-src=\"../a/\" \
         data-tx-hash=\"sha256-00\"><p><img src=\"fig.png\" alt=\"c\"></p></div>",
    );
    let main = main_of(&a.html);
    assert!(main.contains("<img src=\"fig.png\" alt=\"c\">"), "{main}");
    assert_eq!(warning_codes(&a), [W_IMG_SIZE]);
}

/// Phase 13 decision E (spec §7.1 amendment), 04 M12(a), R7: in a copy on
/// another page, a relative picture points at the file the source page
/// publishes, through `data-tx-src`, and takes its size from the source
/// entry's media; a URL stays and a missing file stays unsized.
/// `fragments.json` keeps the copy as the source page has it, and
/// `data-tx-hash` is its hash.
#[test]
fn m12_copy_pictures_point_at_the_source_page() {
    let body = "[]{anchor-block=fig}![c](a%20b.png) ![n](gone.png) \
                ![f](https://example.org/x.png)";
    let top = |id: &str, body: &str| {
        (
            format!("_source/{id}.md"),
            format!(
                "+++\nid = \"{id}\"\nmodule = \"t.root@1\"\n+++\n::: title\nT\n:::\n\
                 ::: body\n{body}\n:::\n"
            ),
        )
    };
    let mut rc = site_with(
        "publish",
        files(),
        &[
            kid_entry("src", "S", "", body),
            kid_entry("near", "N", "", "![](tx:src#fig)"),
            top("notes", "![](tx:src#fig)"),
        ],
    );
    let json = rc.fragments_json("src").ok().flatten().unwrap_or_default();
    let frag: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let copy = frag["fig"]["html"].as_str().unwrap_or_default();
    assert!(copy.contains("<img src=\"a%20b.png\" alt=\"c\">"), "{copy}");
    let hash = frag["fig"]["hash"].as_str().unwrap_or_default();
    for (page, base) in [("notes", "../blog/src/"), ("near", "../src/")] {
        let out = rc.render_preview(page).expect("rendered");
        let main = out.page.map(|p| p.main).unwrap_or_default();
        for want in [
            format!("data-tx-src=\"{base}\" data-tx-hash=\"{hash}\""),
            format!("<img src=\"{base}a%20b.png\" alt=\"c\" width=\"640\" height=\"480\">"),
            format!("<img src=\"{base}gone.png\" alt=\"n\">"),
            "<img src=\"https://example.org/x.png\" alt=\"f\">".to_owned(),
        ] {
            assert!(main.contains(&want), "{want}\n{main}");
        }
    }
    // A module's own embed, for the caller's page.
    call(&mut rc, "t.root", Some("notes"));
    let div = rc.embed("src", "fig").unwrap_or_default();
    assert!(div.contains("<img src=\"../blog/src/a%20b.png\""), "{div}");
}
