//! The sanitizer's gadget corpus (04 M6, T4.4, T4.5, T8.3, T8.7; phase 09
//! task 6), shared by the gadget tests (`gadgets.rs`) and the reparse
//! differential (`differential.rs`, phase 09 task 7).
//!
//! Every gadget is run through all three profiles. `module` and `excerpt`
//! must always return markup; what `svg` must do is in [`Gadget::svg`].
//! Gadget names start with the group they belong to; the inputs of the
//! five ammonia advisories are named after them.

#![allow(clippy::panic)]

use std::sync::LazyLock;

use render_core::sanitize::Profile;

/// A profile, by name (the differential's `profile` field).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Module,
    Excerpt,
    Svg,
}

impl Kind {
    pub(crate) const ALL: [Kind; 3] = [Kind::Module, Kind::Excerpt, Kind::Svg];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Module => "module",
            Kind::Excerpt => "excerpt",
            Kind::Svg => "svg",
        }
    }

    /// The profile; `module` declares [`CUSTOM_ELEMENTS`].
    pub(crate) fn profile(self) -> Profile<'static> {
        match self {
            Kind::Module => Profile::Module {
                custom_elements: &CUSTOM,
            },
            Kind::Excerpt => Profile::Excerpt,
            Kind::Svg => Profile::Svg,
        }
    }
}

/// The custom elements the test manifest declares (DEC-20 D8).
pub(crate) const CUSTOM_ELEMENTS: [&str; 2] = ["x-gallery", "site-card"];

static CUSTOM: LazyLock<Vec<String>> =
    LazyLock::new(|| CUSTOM_ELEMENTS.iter().map(|s| (*s).to_owned()).collect());

/// What the `svg` profile must do with a gadget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Svg {
    /// An SVG file it reads: the output must be neutralized.
    Reads,
    /// A file it refuses with E-SVG.
    Refuses,
    /// An HTML fragment: refused, or read and neutralized.
    Either,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Gadget {
    pub name: &'static str,
    pub input: &'static str,
    pub svg: Svg,
}

const fn html(name: &'static str, input: &'static str) -> Gadget {
    Gadget {
        name,
        input,
        svg: Svg::Either,
    }
}

const fn svg_file(name: &'static str, input: &'static str) -> Gadget {
    Gadget {
        name,
        input,
        svg: Svg::Reads,
    }
}

const fn refused(name: &'static str, input: &'static str) -> Gadget {
    Gadget {
        name,
        input,
        svg: Svg::Refuses,
    }
}

/// The five ammonia advisories since 2025 (phase 09 decision A), with the
/// raw-text gadgets each one needs (T4.4).
pub(crate) const ADVISORIES: &[Gadget] = &[
    // RUSTSEC-2025-0071: a namespace-incompatible tag parsed as HTML while
    // cleaning, serialized so the browser reads it as foreign content.
    html(
        "rustsec_2025_0071_svg_p_style",
        r#"<svg><p><style><a title="</style><img src=x onerror=alert(1)>"></style></p></svg>"#,
    ),
    html(
        "rustsec_2025_0071_math_mtext_style",
        r#"<math><mtext><style><a title="</style><img src=x onerror=alert(1)>"></style></mtext></math>"#,
    ),
    html(
        "rustsec_2025_0071_svg_desc_textarea",
        r#"<svg><desc><textarea><a title="</textarea><img src=x onerror=alert(1)>"></textarea></desc></svg>"#,
    ),
    html(
        "rustsec_2025_0071_svg_title_noembed",
        r#"<svg><title><noembed><img title="</noembed><img src=x onerror=alert(1)>"></noembed></title></svg>"#,
    ),
    html(
        "rustsec_2025_0071_svg_style_markup",
        r#"<svg><style><img src=x onerror=alert(1)></style></svg>"#,
    ),
    // RUSTSEC-2026-0193: `annotation-xml` is an integration point only
    // with `encoding="text/html"` or `application/xhtml+xml`.
    html(
        "rustsec_2026_0193_annotation_xml_style",
        r#"<math><annotation-xml encoding="text/html"><style><img src=x onerror=alert(1)></style></annotation-xml></math>"#,
    ),
    html(
        "rustsec_2026_0193_annotation_xml_title",
        r#"<math><annotation-xml encoding="application/xhtml+xml"><title><a title="</title><img src=x onerror=alert(1)>"></title></annotation-xml></math>"#,
    ),
    html(
        "rustsec_2026_0193_annotation_xml_case",
        r#"<math><semantics><annotation-xml encoding="TEXT/HTML"><xmp><a title="</xmp><img src=x onerror=alert(1)>"></xmp></annotation-xml></semantics></math>"#,
    ),
    html(
        "rustsec_2026_0193_annotation_xml_svg",
        r#"<math><annotation-xml encoding="text/html"><svg><style><img src=x onerror=alert(1)></style></svg></annotation-xml></math>"#,
    ),
    html(
        "rustsec_2026_0193_annotation_xml_in_svg",
        r#"<svg><annotation-xml encoding="text/html"><style><img src=x onerror=alert(1)></style></annotation-xml></svg>"#,
    ),
    // RUSTSEC-2026-0213: SVG animation writes `href` from `to`, `from`
    // or `values`.
    html(
        "rustsec_2026_0213_set_href_inline",
        r#"<svg><a><set attributeName="href" to="javascript:alert('SET_XSS')"></set><text y="30">Click set</text></a></svg>"#,
    ),
    html(
        "rustsec_2026_0213_animate_values_inline",
        r#"<svg><a><animate attributeName="href" values="javascript:alert(1)"></animate><text y="30">Click animate</text></a></svg>"#,
    ),
    html(
        "rustsec_2026_0213_animate_from_to_inline",
        r##"<svg><a href="#x"><animate attributeName="href" from="javascript:alert(1)" to="javascript:alert(2)" dur="1s"/><text>x</text></a></svg>"##,
    ),
    html(
        "rustsec_2026_0213_set_xlink_href_inline",
        r##"<svg><a xlink:href="#"><set attributeName="xlink:href" to="javascript:alert(1)"/><text>x</text></a></svg>"##,
    ),
    svg_file(
        "rustsec_2026_0213_set_href_file",
        "<svg xmlns=\"http://www.w3.org/2000/svg\">\n  <a>\n    <set attributeName=\"href\" to=\"javascript:alert('SET_XSS')\"></set>\n    <text y=\"30\">Click set</text>\n  </a>\n</svg>",
    ),
    svg_file(
        "rustsec_2026_0213_animate_xlink_file",
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><a xlink:href="https://example.org/"><animate attributeName="xlink:href" values="javascript:alert(1);javascript:alert(2)" dur="1s"/><animateTransform attributeName="transform" type="rotate" from="0" to="1"/><animateMotion path="M0 0"/><text y="20">x</text></a></svg>"#,
    ),
    // RUSTSEC-2026-0373: CSS `url(` matched case-sensitively.
    html(
        "rustsec_2026_0373_style_attr",
        r#"<div style='background:URL("https://evil.com/ping");'>ok</div>"#,
    ),
    html(
        "rustsec_2026_0373_svg_fill",
        r#"<svg><rect width="10" height="10" fill='URL("https://evil.example/ping")'/></svg>"#,
    ),
    html(
        "rustsec_2026_0373_svg_mixed_case",
        r##"<svg><rect fill="Url(https://evil.example/a)" filter="uRl( 'https://evil.example/f' )" mask="url(#m) URL(//evil.example/m)" stroke="url(#ok)"/></svg>"##,
    ),
    svg_file(
        "rustsec_2026_0373_svg_file",
        r##"<svg xmlns="http://www.w3.org/2000/svg"><style>rect{fill:URL("https://evil.example/ping")}</style><rect style="fill:URL('https://evil.example/s')" fill="URL(&quot;https://evil.example/f&quot;)" clip-path="URL(#c)"/><circle r="1" fill="u\72l(https://evil.example/e)"/></svg>"##,
    ),
    // RUSTSEC-2026-0533: MathML text integration points and
    // `foreignObject` holding the other foreign namespace.
    html(
        "rustsec_2026_0533_math_mi_svg_style",
        r#"<math><mi><svg><style><img src=x onerror=alert(1)></style></svg></mi></math>"#,
    ),
    html(
        "rustsec_2026_0533_foreignobject_math_mi",
        r#"<svg><foreignObject><math><mi><style><img src=x onerror=alert(1)></style></mi></math></foreignObject></svg>"#,
    ),
    html(
        "rustsec_2026_0533_mtext_svg_foreignobject",
        r#"<math><mtext><svg><foreignObject><style><a title="</style><img src=x onerror=alert(1)>"></style></foreignObject></svg></mtext></math>"#,
    ),
    html(
        "rustsec_2026_0533_foreignobject_svg_style",
        r#"<svg><foreignObject><svg><style><img src=x onerror=alert(1)></style></svg></foreignObject></svg>"#,
    ),
    html(
        "rustsec_2026_0533_mo_svg_title",
        r#"<math><mo><svg><title><style><img src=x onerror=alert(1)></style></title></svg></mo></math>"#,
    ),
    html(
        "rustsec_2026_0533_ms_svg_desc_xmp",
        r#"<math><ms><svg><desc><xmp><a title="</xmp><img src=x onerror=alert(1)>"></xmp></desc></svg></ms></math>"#,
    ),
    html(
        "rustsec_2026_0533_mn_foreignobject_textarea",
        r#"<math><mn><svg><foreignObject><textarea><img title="</textarea><img src=x onerror=alert(1)>"></textarea></foreignObject></svg></mn></math>"#,
    ),
];

/// Namespace-confusion mXSS: the DOMPurify bypasses and their relatives
/// (T4.4).
pub(crate) const MXSS: &[Gadget] = &[
    html(
        "mxss_svg_end_p_style",
        r#"<svg></p><style><a id="</style><img src=1 onerror=alert(1)>">"#,
    ),
    html(
        "mxss_svg_p_style",
        r#"<svg><p><style><a id="</style><img src=1 onerror=alert(1)>">"#,
    ),
    html(
        "mxss_math_table_mglyph_style",
        r#"<math><mtext><table><mglyph><style><img src=x onerror=alert(1)>"#,
    ),
    html(
        "mxss_math_table_mglyph_comment",
        r#"<math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;/mglyph&gt;&lt;img&Tab;src=1&Tab;onerror=alert(1)&gt;">"#,
    ),
    html(
        "mxss_math_table_malignmark_style",
        r#"<math><mtext><table><malignmark><style><img src=x onerror=alert(1)>"#,
    ),
    html(
        "mxss_nested_form_mglyph",
        r#"<form><math><mtext></form><form><mglyph><style></math><img src onerror=alert(1)>"#,
    ),
    html(
        "mxss_h1_a_h6_mglyph",
        r#"<math><mtext><h1><a><h6></a></h6><mglyph><svg><mtext><style><a title="</style><img src onerror=alert(1)>"></style></h1>"#,
    ),
    html(
        "mxss_math_mi_mglyph_svg",
        r#"<math><mi><mglyph><svg><mtext><style><img src=x onerror=alert(1)>"#,
    ),
    html(
        "mxss_svg_cdata",
        r#"<svg><![CDATA[><img src=x onerror=alert(1)>]]></svg>"#,
    ),
    html(
        "mxss_svg_title_cdata",
        r#"<svg><title><![CDATA[</title><img src=x onerror=alert(1)>]]></title></svg>"#,
    ),
    html(
        "mxss_svg_desc_breakout",
        r#"<svg><desc><p>x</p><img src=x onerror=alert(1)></desc></svg>"#,
    ),
    html(
        "mxss_svg_font_color_breakout",
        r#"<svg><font color=red><img src=x onerror=alert(1)></font></svg>"#,
    ),
    html(
        "mxss_svg_table_breakout",
        r#"<svg><table><td><img src=x onerror=alert(1)>"#,
    ),
    html(
        "mxss_svg_comment",
        r#"<svg><!--</svg><img src=x onerror=alert(1)>--></svg>"#,
    ),
    html(
        "mxss_svg_desc_svg_style",
        r#"<svg><desc><svg><style><img src=x onerror=alert(1)></style></svg></desc></svg>"#,
    ),
    html(
        "mxss_svg_title_attr_breakout",
        r#"<svg><title><a title="</title><img src=x onerror=alert(1)>"></a></title></svg>"#,
    ),
    html(
        "mxss_table_svg_foster",
        r#"<table><svg><desc><table></table></desc><style><img src=x onerror=alert(1)></style></svg></table>"#,
    ),
    html(
        "mxss_select_template_style",
        r#"<select><template><style><img src=x onerror=alert(1)></style></template></select>"#,
    ),
    html(
        "mxss_select_svg_style",
        r#"<select><svg><style><img src=x onerror=alert(1)></style></svg></select>"#,
    ),
    html(
        "mxss_foreignobject_iframe_srcdoc",
        r#"<svg><foreignObject><iframe srcdoc="&lt;script&gt;alert(1)&lt;/script&gt;"></iframe></foreignObject></svg>"#,
    ),
    html(
        "mxss_math_href",
        r#"<math href="javascript:alert(1)">CLICKME</math>"#,
    ),
    html(
        "mxss_math_maction_xlink",
        r#"<math><maction actiontype="statusline#http://example.org/" xlink:href="javascript:alert(2)">CLICKME</maction></math>"#,
    ),
    html(
        "mxss_svg_a_xlink_javascript",
        r#"<svg><a xlink:href="javascript:alert(1)"><text x="20" y="20">XSS</text></a></svg>"#,
    ),
    html(
        "mxss_svg_use_data_url",
        r#"<svg><use href="data:image/svg+xml;base64,PHN2ZyBpZD0neCcgeG1sbnM9J2h0dHA6Ly93d3cudzMub3JnLzIwMDAvc3ZnJz48aW1hZ2UgaHJlZj0nMScgb25lcnJvcj0nYWxlcnQoMSknLz48L3N2Zz4=#x"/></svg>"#,
    ),
    html(
        "mxss_svg_animate_onbegin",
        r#"<svg><animate onbegin=alert(1) attributeName=x dur=1s></svg>"#,
    ),
    html(
        "mxss_svg_image_onerror",
        r#"<svg><image href=x onerror=alert(1)></image></svg>"#,
    ),
    html(
        "mxss_svg_script",
        r#"<svg><script xlink:href="data:,alert(1)"></script><script>alert(1)</script><rect/></svg>"#,
    ),
    html(
        "mxss_svg_uppercase",
        r#"<SVG><FOREIGNOBJECT><IMG SRC=x ONERROR=alert(1)></FOREIGNOBJECT><SET ATTRIBUTENAME=href TO=javascript:alert(1)><A XLINK:HREF=javascript:alert(1)><TEXT>t</TEXT></A></SVG>"#,
    ),
    html(
        "mxss_comment_breakout",
        r#"<!--><img src=x onerror=alert(1)>--><!-- --!><img src=x onerror=alert(2)> --><!--!>x"#,
    ),
    html(
        "mxss_markup_in_attribute",
        r#"<a title="<svg><style><img src=x onerror=alert(1)>">t</a><img alt="</noscript><img src=x onerror=alert(2)>" src="a.png">"#,
    ),
    html(
        "mxss_escaped_text_stays_text",
        r#"<p>&lt;script&gt;alert(1)&lt;/script&gt; &lt;img src=x onerror=alert(1)&gt;</p>"#,
    ),
    html(
        "mxss_dropped_elements",
        r#"<iframe src="javascript:alert(1)"></iframe><object data="javascript:alert(1)"></object><embed src="javascript:alert(1)"><base href="javascript:/a/-alert(1)///////"><meta http-equiv="refresh" content="0;url=javascript:alert(1)"><link rel=stylesheet href="https://evil.example/x.css"><frameset onload=alert(1)><frame src="javascript:alert(1)"></frameset><applet code="x"></applet><param name=x value=y><isindex action="javascript:alert(1)" type=image>"#,
    ),
    html(
        "mxss_event_handlers",
        r#"<details open ontoggle=alert(1)><summary onclick=alert(1)>s</summary></details><video><source onerror=alert(1)></video><body onload=alert(1)><input type=image src=x onerror=alert(1)><p onmouseover=alert(1) ONCLICK=alert(1) onfocus =alert(1)>x</p>"#,
    ),
];

/// `<noscript>`, `<template>` and the other raw-text and RCDATA elements
/// (T4.4): a page load parses them with scripting on; `DOMParser` and
/// other contexts don't.
pub(crate) const RAW_TEXT: &[Gadget] = &[
    html(
        "raw_noscript_title",
        r#"<noscript><p title="</noscript><img src=x onerror=alert(1)>"></noscript>"#,
    ),
    html(
        "raw_noscript_style",
        r#"<noscript><style></noscript><img src=x onerror=alert(1)></style></noscript>"#,
    ),
    html(
        "raw_noscript_nested",
        r#"<noscript><noscript></noscript><img src=x onerror=alert(1)></noscript>"#,
    ),
    html(
        "raw_noscript_in_svg",
        r#"<svg><noscript><img src=x onerror=alert(1)></noscript></svg>"#,
    ),
    html(
        "raw_template_shadowroot_open",
        r#"<template shadowrootmode=open><img src=x onerror=alert(1)></template>"#,
    ),
    html(
        "raw_template_shadowroot_closed",
        r#"<div><template shadowrootmode="closed"><slot></slot><img src=x onerror=alert(1)></template>light</div>"#,
    ),
    html(
        "raw_template_shadowroot_nested",
        r#"<div><template shadowrootmode=open shadowrootdelegatesfocus><template shadowrootmode=open><script>alert(1)</script></template></template></div>"#,
    ),
    html(
        "raw_template_style",
        r#"<template><style></template><img src=x onerror=alert(1)></style></template>"#,
    ),
    html(
        "raw_template_in_table",
        r#"<table><template><tr><td><img src=x onerror=alert(1)></td></tr></template></table>"#,
    ),
    html(
        "raw_template_in_svg",
        r#"<svg><template><img src=x onerror=alert(1)></template></svg>"#,
    ),
    html(
        "raw_textarea",
        r#"<textarea><img title="</textarea><img src=x onerror=alert(1)>"></textarea>"#,
    ),
    html(
        "raw_title",
        r#"<title><img title="</title><img src=x onerror=alert(1)>"></title>"#,
    ),
    html(
        "raw_xmp",
        r#"<xmp><p title="</xmp><img src=x onerror=alert(1)>"></xmp>"#,
    ),
    html(
        "raw_noembed",
        r#"<noembed><p title="</noembed><img src=x onerror=alert(1)>"></noembed>"#,
    ),
    html(
        "raw_noframes",
        r#"<noframes><p title="</noframes><img src=x onerror=alert(1)>"></noframes>"#,
    ),
    html(
        "raw_iframe",
        r#"<iframe><p title="</iframe><img src=x onerror=alert(1)>"></iframe>"#,
    ),
    html(
        "raw_plaintext",
        r#"<p>a</p><plaintext></plaintext><img src=x onerror=alert(1)>"#,
    ),
    html(
        "raw_script_escaped",
        r#"<script><!--<script></script><img src=x onerror=alert(1)>--></script>"#,
    ),
    html(
        "raw_style_comment",
        r#"<style><!--</style><img src=x onerror=alert(1)>--></style>"#,
    ),
];

/// DOM clobbering through `id` and `name` (T8.7): `excerpt` drops both.
pub(crate) const CLOBBERING: &[Gadget] = &[
    html(
        "clobber_a_default_view",
        r#"<a id=defaultView name=cookie href="https://example.org/">x</a>"#,
    ),
    html(
        "clobber_img_name",
        r#"<img name=getElementById src=a.png><img id=body src=b.png>"#,
    ),
    html(
        "clobber_form_input",
        r#"<form id=x name=forms><input name=attributes><input id=nodeName name=parentNode></form>"#,
    ),
    html(
        "clobber_collection",
        r#"<a id=CONFIG></a><a id=CONFIG name=url href="https://evil.example/">x</a>"#,
    ),
    html(
        "clobber_proto",
        r#"<div id=__proto__><span id=location>l</span><button name=submit id=constructor>b</button></div>"#,
    ),
    html(
        "clobber_output_fieldset",
        r#"<fieldset name=elements id=f><output name=value id=o for=f>1</output></fieldset>"#,
    ),
    html(
        "clobber_svg_id",
        r#"<svg><rect id=defaultView name=x></rect></svg>"#,
    ),
    html(
        "clobber_dropped_carriers",
        r#"<object name=x id=o1></object><embed name=y id=e1><iframe name=z id=i1></iframe><map name=m id=m1></map>"#,
    ),
];

/// The page runtime's reserved vocabulary (T4.5): the `tx` script gadget
/// and its relatives. `excerpt` and `svg` strip it; `module` keeps it in
/// iteration 1 (SEC5).
pub(crate) const RESERVED: &[Gadget] = &[
    html(
        "tx_gadget",
        r#"<div class="tx" data-tx-src="https://evil.example/fragments.json" data-tx-hash="x">x</div>"#,
    ),
    html(
        "tx_gadget_mixed_classes",
        r#"<div class="keep tx  other" data-tx-src="../a/">y</div>"#,
    ),
    html(
        "tx_gadget_whitespace_classes",
        r#"<div class="&#9;tx&#10;keep&#12;" data-tx-src="//evil.example/">z</div>"#,
    ),
    html(
        "tx_gadget_uppercase_attributes",
        r#"<DIV CLASS="tx" DATA-TX-SRC="https://evil.example/">u</DIV>"#,
    ),
    html(
        "tx_ann_vocabulary",
        r#"<span class="ann-seg ann-focus" data-ann="a1" data-ann-in="a1" data-annotation="x" data-annx="y">t</span>"#,
    ),
    html(
        "tx_math_and_fields",
        r#"<span class="math" data-requires-js data-field="title">\alert</span>"#,
    ),
    html(
        "tx_inline_svg",
        r#"<svg><g class="tx ann-x" data-tx-src="https://evil.example/"><rect/></g></svg>"#,
    ),
    html(
        "tx_custom_element",
        r#"<x-gallery class="tx" data-tx-src="https://evil.example/" data-field="x">c</x-gallery>"#,
    ),
    svg_file(
        "tx_svg_file",
        r#"<svg xmlns="http://www.w3.org/2000/svg" class="tx" data-tx-src="https://evil.example/"><rect class="math ann-seg keep" data-ann="a" data-requires-js="" data-field="f" data-other="1"/></svg>"#,
    ),
];

/// Entity and encoding tricks (T4.4): character references, NUL, line
/// separators, no-break spaces, overlong-looking sequences and case.
pub(crate) const ENCODING: &[Gadget] = &[
    html(
        "enc_decimal_reference",
        r#"<a href="&#106;avascript:alert(1)">a</a><a href="&#0000106avascript:alert(1)">b</a><a href="&#106&#97&#118&#97&#115&#99&#114&#105&#112&#116&#58alert(1)">c</a>"#,
    ),
    html(
        "enc_hex_reference",
        r#"<a href="&#x6A;&#x61;&#x76;&#x61;&#x73;&#x63;&#x72;&#x69;&#x70;&#x74;&#x3A;alert(1)">a</a><a href="&#x0000006A;avascript:alert(1)">b</a><a href="javascript&#x3A;alert(1)">c</a>"#,
    ),
    html(
        "enc_tab_newline_references",
        r#"<a href="jav&#x09;ascript:alert(1)">a</a><a href="jav&#x0A;ascript:alert(1)">b</a><a href="j&#x0D;avascript:alert(1)">c</a><a href="java&Tab;script:alert(1)">d</a><a href="java&NewLine;script:alert(1)">e</a>"#,
    ),
    html(
        "enc_named_colon",
        r#"<a href="javascript&colon;alert(1)">a</a><a href="javascript&#58;alert(1)">b</a><a href="javascript&#0058alert(1)">c</a>"#,
    ),
    html(
        "enc_leading_controls",
        "<a href=\"&#x1;javascript:alert(1)\">a</a><a href=\" &#14;javascript:alert(1)\">b</a><a href=\"\u{1}\u{2}javascript:alert(1)\">c</a><a href=\"&Tab;javascript:alert(1)\">d</a><a href=\"&NewLine;javascript:alert(1)\">e</a><a href=\"  javascript:alert(1)  \">f</a>",
    ),
    html(
        "enc_nul",
        "<a href=\"java&#0;script:alert(1)\">a</a><a href=\"java\u{0}script:alert(1)\">b</a><img src=x o\u{0}nerror=alert(1)><scr\u{0}ipt>alert(1)</scr\u{0}ipt><svg>\u{0}<script>alert(1)</script><text>\u{0}</text></svg><p>\u{0}</p>",
    ),
    html(
        "enc_line_separator_nbsp",
        "<a href=\"&#x2028;javascript:alert(1)\">a</a><a href=\"\u{2028}javascript:alert(1)\">b</a><a href=\"&nbsp;javascript:alert(1)\">c</a><a href=\"\u{a0}javascript:alert(1)\">d</a><a href=\"\u{feff}javascript:alert(1)\">e</a><p>\u{2028}\u{2029}&nbsp;\u{a0}</p>",
    ),
    html(
        "enc_overlong_looking",
        "<a href=\"%C0%BCscript%C0%BE\">a</a><a href=\"&#x110000;javascript:alert(1)\">b</a><a href=\"&#xD800;javascript:alert(1)\">c</a><a href=\"&#128;javascript:alert(1)\">d</a><p>&#x3C;script&#x3E;alert(1)&#x3C;/script&#x3E;</p><p>\u{ff1c}script\u{ff1e}alert(1)\u{ff1c}/script\u{ff1e}</p><a href=\"javas&#99;ript:alert(1)\">e</a>",
    ),
    html(
        "enc_case_games",
        r#"<a href="JaVaScRiPt:alert(1)">a</a><A HREF="JAVASCRIPT:alert(1)">b</A><IMG SRC="jAvAsCrIpT:alert(1)"><a href="VBSCRIPT:msgbox(1)">c</a><a href="DATA:text/html,<script>alert(1)</script>">d</a><ScRiPt>alert(1)</sCrIpT>"#,
    ),
    html(
        "enc_unterminated_and_escaped",
        r#"<a href="&amp;#106;avascript:alert(1)">a</a><a href="https://example.org/?a=1&notit=2&amp=3">b</a><p title="&quot;&gt;&lt;img src=x onerror=alert(1)&gt;">q</p><p>&notit; &notin; &amp &lt</p>"#,
    ),
];

/// `javascript:`, `vbscript:` and `data:text/html`, plain, nested and
/// obfuscated, in every URL attribute (T4.4).
pub(crate) const URLS: &[Gadget] = &[
    html(
        "url_a_href",
        r#"<a href="javascript:alert(1)">a</a><a href="javascript:javascript:alert(1)">b</a><a href="javascript://%0aalert(1)">c</a><a href="vbscript:msgbox(1)">d</a><a href="data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==">e</a><a href="https://example.org/" ping="https://evil.example/">f</a>"#,
    ),
    html(
        "url_rooted_and_backslash",
        r#"<a href="//evil.example/x">a</a><a href="\\evil.example">b</a><a href="/\evil.example">c</a><a href="\/evil.example">d</a><a href="/root">e</a><a href="mailto:a@example.org">f</a><a href="https:&#x2F;&#x2F;example.org/">g</a>"#,
    ),
    html(
        "url_img_src",
        r#"<img src="javascript:alert(1)"><img src="data:text/html,<script>alert(1)</script>"><img src="data:image/svg+xml,<svg onload=alert(1)>"><img src="data:image/png;base64,iVBORw0KGgo="><img src=" data:image/gif;base64,R0lGOD"><img src="data:image/pngx,AA"><img src="data:image/png%3B,AA">"#,
    ),
    html(
        "url_srcset",
        r#"<img srcset="a.png 1x, javascript:alert(1) 2x"><img srcset="javascript:alert(1)"><img srcset="a.png 1x,javascript:alert(1) 2x"><picture><source srcset="data:text/html,x 1x"><source srcset="a.webp 480w, b.webp 960w"><img src="a.png"></picture>"#,
    ),
    html(
        "url_media",
        r#"<video poster="javascript:alert(1)" src="vbscript:msgbox(1)"><track src="javascript:alert(1)"><source src="data:text/html,x"></video><audio src="data:audio/wav;base64,AA"></audio><video poster="media/p.png" src="media/v.mp4"></video>"#,
    ),
    html(
        "url_cite",
        r#"<blockquote cite="javascript:alert(1)">a</blockquote><q cite="vbscript:x">b</q><del cite="data:text/html,x">c</del><ins cite="https://example.org/">d</ins>"#,
    ),
    html(
        "url_svg_xlink_href",
        r##"<svg><use xlink:href="javascript:alert(1)"/><image xlink:href="javascript:alert(1)"/><image href=" data:image/png;base64,AA"/><linearGradient id=g xlink:href="https://evil.example/g.svg#g"/><use href="other.svg#x"/><use href="#g"/></svg>"##,
    ),
    html(
        "url_rel_opener",
        r#"<a href="https://example.org/" target="_blank" rel="opener">a</a><a href="https://example.org/" target=_blank rel="noreferrer OPENER">b</a><a href="https://example.org/" rel="noopener nofollow">c</a>"#,
    ),
    html(
        "url_svg_css_image_functions",
        r##"<svg><rect mask="image-set('https://evil.example/t.png' 1x)"/><rect mask="-webkit-image-set(&quot;https://evil.example/t.png&quot; 1x)"/><rect fill="cross-fade(url(#a), url(#b))"/><rect mask="src('https://evil.example/t.png')"/><rect filter="image('https://evil.example/t.png')"/><rect fill="url(#a)" transform="rotate(45)"/></svg>"##,
    ),
    html(
        "url_formaction",
        r#"<button formaction="javascript:alert(1)">b</button><input type=submit formaction="javascript:alert(1)"><form action="javascript:alert(1)"><button>x</button></form><form><input type=image formaction=javascript:alert(1) src=x></form>"#,
    ),
];

/// Custom elements (04 M6): only the manifest's names and `<site-slot
/// name>`; no `on*`, `style` or `is`; URL-named attributes checked.
pub(crate) const CUSTOM_GADGETS: &[Gadget] = &[
    html(
        "custom_refused_attributes",
        r#"<x-gallery cols=3 onclick=alert(1) style="color:red" is=x-evil on=x only=y>g</x-gallery>"#,
    ),
    html(
        "custom_url_attributes",
        r#"<x-gallery href="javascript:alert(1)" src="data:text/html,x" poster="vbscript:x" background="javascript:x" cite="javascript:x" srcset="javascript:x 1x" formaction="javascript:x" action="javascript:x" srcdoc="&lt;script&gt;" ping="https://evil.example/">g</x-gallery>"#,
    ),
    html(
        "custom_url_attributes_allowed",
        r#"<site-card href="../a/" src="b.png" cite="https://example.org/" poster="p.png" srcset="a.png 1x" cols="2">ok</site-card>"#,
    ),
    html(
        "custom_not_in_manifest",
        r#"<x-evil onclick=alert(1)>u</x-evil><x-gallery-evil>v</x-gallery-evil><site-cards>w</site-cards>"#,
    ),
    html(
        "custom_site_slot",
        r#"<site-slot name="main" onclick="alert(1)" style="x" data-x="1" title="t" src="javascript:alert(1)">s</site-slot>"#,
    ),
    html(
        "custom_is_attribute",
        r#"<button is="x-gallery">b</button><p is="site-card">p</p>"#,
    ),
    html(
        "custom_uppercase",
        r#"<X-GALLERY ONCLICK=x Cols=4>u</X-GALLERY>"#,
    ),
    html(
        "custom_in_svg",
        r#"<svg><x-gallery><text>t</text></x-gallery><site-slot name=a>s</site-slot></svg>"#,
    ),
    html(
        "custom_holding_scripts",
        r#"<x-gallery><script>alert(1)</script><svg><script>alert(1)</script></svg><math><mi>x</mi></math></x-gallery>"#,
    ),
];

/// Uploaded SVG files the `svg` profile reads (T8.3).
pub(crate) const SVG_FILES: &[Gadget] = &[
    svg_file(
        "svg_css_image_functions",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="10" height="10" mask="image-set('https://evil.example/t.png' 1x)"/><rect width="10" height="10" cursor="url(https://evil.example/c.png), auto" mask="cross-fade(url(#a), url(#b))"/><rect width="10" height="10" fill="rgb(0 0 0)"/></svg>"#,
    ),
    svg_file(
        "svg_script_and_handlers",
        r#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"><script>alert(1)</script><script xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="https://evil.example/x.js"/><rect width="10" height="10" onclick="alert(1)" onmouseover="alert(2)"/></svg>"#,
    ),
    svg_file(
        "svg_script_cdata",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><script type="text/javascript"><![CDATA[ alert(1) ]]></script><circle r="5"/></svg>"#,
    ),
    svg_file(
        "svg_foreign_object",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><foreignObject width="100" height="100"><div xmlns="http://www.w3.org/1999/xhtml"><img src="x" onerror="alert(1)"/></div></foreignObject><g><text>ok</text></g></svg>"#,
    ),
    svg_file(
        "svg_animation_elements",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><animate onbegin="alert(1)" attributeName="x" dur="1s"/><set onend="alert(1)" attributeName="onload" to="alert(1)"/><rect width="1"><animate attributeName="fill" values="red;blue" dur="1s"/><animateColor attributeName="fill" to="red"/></rect><discard begin="1s"/></svg>"#,
    ),
    svg_file(
        "svg_external_references",
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image href="https://evil.example/a.png"/><image xlink:href="data:image/png;base64,AAAA"/><image href="data:image/svg+xml;base64,AAAA"/><image href="data:text/html,x"/><use href="other.svg#x"/><use xlink:href="#ok"/><use href="#ok2"/><use xlink:href="javascript:alert(1)"/><linearGradient id="g" href="https://evil.example/g.svg#g"/><feImage href="https://evil.example/i.png"/><textPath href="//evil.example/p#p">t</textPath></svg>"##,
    ),
    svg_file(
        "svg_url_paint",
        r##"<svg xmlns="http://www.w3.org/2000/svg"><rect fill="url(http://evil.example/p.svg#p)" stroke="url(#g)" filter="url( 'https://evil.example/f' )" marker-start="url(other.svg#m)" clip-path="url(&quot;//evil.example/c&quot;)" mask="url(#m)"/></svg>"##,
    ),
    svg_file(
        "svg_style",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><style>@import url(https://evil.example/x.css); rect{fill:red}</style><rect style="fill:url(https://evil.example/x)" width="1"/></svg>"#,
    ),
    svg_file(
        "svg_links",
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><a xlink:href="javascript:alert(1)"><text>x</text></a><a href="javascript:alert(2)"><circle r="3"/></a><a href="https://example.org/" target="_blank"><text>y</text></a></svg>"#,
    ),
    svg_file(
        "svg_html_inside",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><html:script xmlns:html="http://www.w3.org/1999/xhtml">alert(1)</html:script><div xmlns="http://www.w3.org/1999/xhtml"><img src="x" onerror="alert(1)"/>h</div><iframe xmlns="http://www.w3.org/1999/xhtml" src="javascript:alert(1)"/></svg>"#,
    ),
    svg_file(
        "svg_mathml_inside",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi><maction actiontype="statusline" href="javascript:alert(1)">m</maction></math></svg>"#,
    ),
    svg_file(
        "svg_handler_listener",
        r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:ev="http://www.w3.org/2001/xml-events"><handler type="application/ecmascript" ev:event="load">alert(1)</handler><listener event="click" handler="#h"/><rect ev:onclick="alert(1)" width="1"/></svg>"##,
    ),
    svg_file(
        "svg_prefixed_root",
        r#"<s:svg xmlns:s="http://www.w3.org/2000/svg"><s:script>alert(1)</s:script><s:rect width="1"/></s:svg>"#,
    ),
    svg_file(
        "svg_cdata_and_entities",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><![CDATA[</text><script>alert(1)</script>]]><text><![CDATA[<img src=x onerror=alert(1)>]]> &lt;script&gt;alert(1)&lt;/script&gt; &amp; &#x3C;img src=x onerror=alert(1)&#x3E;</text></svg>"#,
    ),
    svg_file(
        "svg_xml_base_and_space",
        r##"<svg xmlns="http://www.w3.org/2000/svg" xml:base="https://evil.example/" xml:space="preserve" xml:lang="en"><use href="#a"/></svg>"##,
    ),
    svg_file(
        "svg_stylesheet_pi",
        r#"<?xml version="1.0"?><?xml-stylesheet href="https://evil.example/x.css" type="text/css"?><svg xmlns="http://www.w3.org/2000/svg"><?evil alert(1)?><rect width="1"/></svg>"#,
    ),
    svg_file(
        "svg_doctype_public_id",
        r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg xmlns="http://www.w3.org/2000/svg"><rect width="1"/></svg>"#,
    ),
    svg_file(
        "svg_doctype_system_id",
        r#"<!DOCTYPE svg SYSTEM "https://evil.example/x.dtd"><svg xmlns="http://www.w3.org/2000/svg"><rect width="1"/></svg>"#,
    ),
    svg_file(
        "svg_attribute_whitespace",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect fill="red&#10;" transform="translate(1&#9;2)" width="1&#13;"/><text>a&#13;b</text></svg>"#,
    ),
    svg_file(
        "svg_inkscape",
        r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!-- Created with Inkscape (http://www.inkscape.org/) -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg
   width="210mm"
   height="297mm"
   viewBox="0 0 210 297"
   version="1.1"
   id="svg5"
   inkscape:version="1.3 (0e150ed6c4, 2023-07-21)"
   sodipodi:docname="drawing.svg"
   xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"
   xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"
   xmlns:xlink="http://www.w3.org/1999/xlink"
   xmlns="http://www.w3.org/2000/svg"
   xmlns:svg="http://www.w3.org/2000/svg"
   xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
   xmlns:cc="http://creativecommons.org/ns#"
   xmlns:dc="http://purl.org/dc/elements/1.1/">
  <sodipodi:namedview id="namedview7" pagecolor="#ffffff" inkscape:zoom="0.7" />
  <defs id="defs2">
    <linearGradient inkscape:collect="always" id="linearGradient1">
      <stop style="stop-color:#000000;stop-opacity:1;" offset="0" id="stop1" />
      <stop stop-color="#ffffff" offset="1" id="stop2" />
    </linearGradient>
    <linearGradient xlink:href="#linearGradient1" id="linearGradient3" x1="10" y1="10" x2="100" y2="100" gradientUnits="userSpaceOnUse" />
  </defs>
  <metadata id="metadata1"><rdf:RDF><cc:Work rdf:about=""><dc:format>image/svg+xml</dc:format></cc:Work></rdf:RDF></metadata>
  <g inkscape:label="Layer 1" inkscape:groupmode="layer" id="layer1">
    <rect style="fill:url(#linearGradient3);stroke:#000000" fill="url(#linearGradient3)" id="rect1" width="80" height="60" x="20" y="30" />
    <path d="M 20,120 C 60,100 100,140 140,120" fill="none" stroke="#1a1a1a" stroke-width="2" id="path1" sodipodi:nodetypes="cc" />
    <text xml:space="preserve" x="20" y="200" id="text1" font-size="12"><tspan sodipodi:role="line" id="tspan1" x="20" y="200">Hello</tspan></text>
  </g>
</svg>
"##,
    ),
    svg_file(
        "svg_illustrator",
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- Generator: Adobe Illustrator 27.0.0, SVG Export Plug-In . SVG Version: 6.00 Build 0)  -->\n<svg version=\"1.1\" id=\"Layer_1\" xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" x=\"0px\" y=\"0px\"\n\t viewBox=\"0 0 100 100\" style=\"enable-background:new 0 0 100 100;\" xml:space=\"preserve\">\n<style type=\"text/css\">\n\t.st0{fill:#FF0000;}\n</style>\n<g>\n\t<circle class=\"st0\" cx=\"50\" cy=\"50\" r=\"40\"/>\n\t<polygon fill=\"#00FF00\" points=\"10,10 20,10 15,20 \"/>\n</g>\n</svg>\n",
    ),
];

/// Files the `svg` profile refuses with E-SVG (T8.3; phase 09 decision C).
pub(crate) const SVG_REFUSED: &[Gadget] = &[
    refused(
        "svg_refused_xxe",
        r#"<!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><svg xmlns="http://www.w3.org/2000/svg"><text>&xxe;</text></svg>"#,
    ),
    refused(
        "svg_refused_billion_laughs",
        r#"<?xml version="1.0"?><!DOCTYPE lolz [<!ENTITY lol "lol"><!ENTITY lol2 "&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;&lol;"><!ENTITY lol3 "&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;&lol2;">]><svg xmlns="http://www.w3.org/2000/svg"><text>&lol3;</text></svg>"#,
    ),
    refused(
        "svg_refused_parameter_entity",
        r#"<!DOCTYPE svg [<!ENTITY % p SYSTEM "https://evil.example/x.dtd"> %p;]><svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ),
    refused(
        "svg_refused_element_declaration",
        r#"<!DOCTYPE svg [<!ELEMENT svg ANY><!ATTLIST svg onload CDATA "alert(1)">]><svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ),
    refused(
        "svg_refused_empty_internal_subset",
        r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [ ]><svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ),
    refused(
        "svg_refused_illustrator_entities",
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\" [\n\t<!ENTITY ns_extend \"http://ns.adobe.com/Extensibility/1.0/\">\n\t<!ENTITY ns_ai \"http://ns.adobe.com/AdobeIllustrator/10.0/\">\n]>\n<svg version=\"1.1\" xmlns:x=\"&ns_extend;\" xmlns:i=\"&ns_ai;\" xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"1\"/></svg>\n",
    ),
    refused(
        "svg_refused_unclosed_doctype",
        r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "#,
    ),
    refused(
        "svg_refused_html_root",
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><svg xmlns="http://www.w3.org/2000/svg"/></body></html>"#,
    ),
    refused("svg_refused_no_namespace", r#"<svg><rect/></svg>"#),
    refused(
        "svg_refused_wrong_namespace",
        r#"<svg xmlns="http://www.w3.org/2000/svg-evil"><rect/></svg>"#,
    ),
    refused(
        "svg_refused_g_root",
        r#"<g xmlns="http://www.w3.org/2000/svg"><rect/></g>"#,
    ),
    refused(
        "svg_refused_math_root",
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi></math>"#,
    ),
    refused(
        "svg_refused_unclosed_element",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect></svg>"#,
    ),
    refused(
        "svg_refused_html_entity",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><text>&nbsp;</text></svg>"#,
    ),
    refused(
        "svg_refused_unquoted_attribute",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width=1/></svg>"#,
    ),
    refused(
        "svg_refused_duplicate_attribute",
        r#"<svg xmlns="http://www.w3.org/2000/svg"><rect width="1" width="2"/></svg>"#,
    ),
    refused(
        "svg_refused_second_root",
        r#"<svg xmlns="http://www.w3.org/2000/svg"/><script xmlns="http://www.w3.org/2000/svg">alert(1)</script>"#,
    ),
    refused(
        "svg_refused_lowercase_doctype",
        r#"<!doctype svg><svg xmlns="http://www.w3.org/2000/svg"/>"#,
    ),
    refused("svg_refused_empty", ""),
    refused("svg_refused_text_only", "just text"),
];

/// Every gadget, in a fixed order.
pub(crate) fn all() -> impl Iterator<Item = &'static Gadget> {
    [
        ADVISORIES,
        MXSS,
        RAW_TEXT,
        CLOBBERING,
        RESERVED,
        ENCODING,
        URLS,
        CUSTOM_GADGETS,
        SVG_FILES,
        SVG_REFUSED,
    ]
    .into_iter()
    .flatten()
}

/// The gadget called `name`.
pub(crate) fn gadget(name: &str) -> &'static Gadget {
    all()
        .find(|g| g.name == name)
        .unwrap_or_else(|| panic!("no gadget called {name}"))
}
