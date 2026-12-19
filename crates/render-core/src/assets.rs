//! Media and module assets (R6, R7, requirement M5; 01 §2.4, §3.4; 04 M8,
//! M12(a); phase 13 decision C).
//!
//! - [`resolve`] (WIT `assets.resolve`): a reference a module renders,
//!   resolved for the caller's instance. A relative reference (`fig.png`,
//!   `img/fig.png`) is a file of the instance's entry, resolved as the
//!   publish view resolves media (DEC-21, L5): against the entry file's
//!   folder, never above it, and for a top-level entry one file that is
//!   neither `_`-prefixed nor `.md`; it must be in the snapshot's files,
//!   with its metadata. `module:<path>` is an asset of the calling module,
//!   else of its nearest ancestor that has it (01 §2.4: the child first;
//!   ancestors never see the child's assets), as the lock resolves the
//!   chain; `<path>` is matched exactly against the package-relative paths
//!   the snapshot lists. The result's `url` is relative to the instance's
//!   page and percent-encoded; `mime`, `bytes`, `width` and `height` come
//!   from the snapshot.
//! - Only media are resolved or copied ([`MEDIA_EXTENSIONS`], compared
//!   case-insensitively): anything else is `E-MEDIA-TYPE`, so no page,
//!   script, stylesheet, `.xml` or `.md` file is ever copied next to a page
//!   (04 M8; the names the build writes, `index.html`, `index.json`,
//!   `fragments.json` and `feed.xml`, are all outside it).
//!
//! - [`copy_plan`] (WIT `build.copy-plan`): the files one published
//!   entry's page uses, from a publish snapshot. Its own media (the
//!   Markdown images of the title, subtitle, body and notes, its header
//!   `image`, and the `copy` files of the excerpts placed in its body),
//!   each resolved as the publish view resolves it, so what is copied is
//!   what is carried (04 M12(a)); then what its module resolved through
//!   `assets.resolve` while rendering it. A destination that is a URL or an
//!   absolute path (`https:`, `data:`, `/x.png`) isn't the site's file and
//!   is left alone; any other must resolve, so a missing file, one outside
//!   the entry's folder or of another type fails the build. Two sources on
//!   one `dest`, case-folded (a case-insensitive file system or Pages
//!   would serve one of them), are `E-MEDIA-COLLISION`. Sorted by `dest`.
//!   The site's default image is the host's to copy, and two entries'
//!   plans can name one `dest` (`blog/a` and `blog/a/b` share a folder),
//!   which only the host, holding every plan, can see.
//!
//! Codes: `E-ASSET-MISSING` (a reference that doesn't resolve to a file
//! of the entry or the module chain, a URL or absolute path included),
//! `E-MEDIA-TYPE`, `E-MEDIA-COLLISION`, and `E-ASSET-CALLER` (no open
//! call, or one without an instance that is a loaded entry: there is no
//! page to resolve against).

use std::collections::{BTreeMap, BTreeSet};

use model::Diagnostic;

use crate::assemble::{percent_encode, publish_only};
use crate::diag::{E_SNAPSHOT, rc_error, shown_code};
use crate::index::{FileMeta, IndexedEntry, SiteIndex};
use crate::publish;

/// A reference that doesn't resolve to a file of the entry or the module
/// chain (R6, requirement M5; phase 13).
pub const E_ASSET_MISSING: &str = "E-ASSET-MISSING";
/// A file outside the media allowlist (04 M8; phase 13 decision C).
pub const E_MEDIA_TYPE: &str = "E-MEDIA-TYPE";
/// Two sources on one destination, case-folded (04 M8; phase 13 decision
/// C).
pub const E_MEDIA_COLLISION: &str = "E-MEDIA-COLLISION";
/// `assets.resolve` without an instance to resolve for: outside any call,
/// or a call whose instance isn't a loaded entry (01 §3.5; phase 13).
pub const E_ASSET_CALLER: &str = "E-ASSET-CALLER";

/// The extensions the build copies (phase 13 decision C): images, video,
/// audio and PDF.
pub const MEDIA_EXTENSIONS: [&str; 16] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "svg", "heic", "heif", "mp4", "webm", "mp3",
    "m4a", "ogg", "wav", "pdf",
];

/// The prefix of a module asset reference (01 §3.4).
pub const MODULE_PREFIX: &str = "module:";

/// Whether `path`'s last segment has a media extension (case-insensitive).
pub fn is_media(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && MEDIA_EXTENSIONS.iter().any(|m| ext.eq_ignore_ascii_case(m))
    })
}

/// A resolved asset (WIT `assets.asset`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// Relative to the instance's page, percent-encoded.
    pub url: String,
    /// The media type the snapshot gives.
    pub mime: String,
    /// The file's size.
    pub bytes: u64,
    /// Pixel width, for images and video.
    pub width: Option<u32>,
    /// Pixel height, for images and video.
    pub height: Option<u32>,
}

/// A file the host copies into `site/` (WIT `build.media-copy`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MediaCopy {
    /// `_source/…`, or `module:<id>@<version>/<path>`.
    pub source: String,
    /// Its path from the site root (`blog/on-margins/fig.png`,
    /// `shared/m/<id>/<version>/<path>`).
    pub dest: String,
}

/// A medium of an entry, resolved.
pub(crate) struct Medium<'a> {
    /// The copy that publishes it.
    pub copy: MediaCopy,
    /// Its path relative to the entry's page.
    pub rel: String,
    /// Its metadata, if the snapshot gives it.
    pub meta: Option<&'a FileMeta>,
}

fn missing(message: String) -> Box<Diagnostic> {
    Box::new(rc_error(E_ASSET_MISSING, message))
}

fn media_type(what: &str) -> Box<Diagnostic> {
    Box::new(rc_error(
        E_MEDIA_TYPE,
        format!(
            "{what} isn't a media file; only {} are published",
            MEDIA_EXTENSIONS.join(", ")
        ),
    ))
}

/// The `_source/` folder of `entry`'s file (`_source/blog`).
fn source_folder(entry: &IndexedEntry) -> &str {
    entry.file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The medium `dest` of `entry` (a Markdown image, the header `image`, an
/// excerpt `copy` file or a relative `assets.resolve` reference): resolved
/// as the publish view resolves it, a media type, in the snapshot's files.
pub(crate) fn entry_medium<'a>(
    index: &'a SiteIndex,
    entry: &IndexedEntry,
    dest: &str,
) -> Result<Medium<'a>, Box<Diagnostic>> {
    let shown = shown_code(dest);
    let source = publish::resolve(&entry.file, dest).ok_or_else(|| {
        missing(format!(
            "{shown} isn't a file in the entry's folder (media sit next to the entry, and a \
             top-level entry's are one file that isn't `_`-prefixed or `.md`)"
        ))
    })?;
    if !is_media(&source) {
        return Err(media_type(&shown));
    }
    if !index.files.contains(&source) {
        return Err(missing(format!(
            "{shown}: {source} isn't in the site's files"
        )));
    }
    let folder = source_folder(entry);
    let rel = source
        .strip_prefix(folder)
        .and_then(|r| r.strip_prefix('/'))
        .unwrap_or(&source)
        .to_owned();
    let dest = match entry.path.as_str() {
        "" => rel.clone(),
        page => format!("{page}/{rel}"),
    };
    Ok(Medium {
        meta: index.meta.get(&source),
        copy: MediaCopy { source, dest },
        rel,
    })
}

/// The pixel size of picture `src` of the entry in `entry_file`, when it
/// resolves to a medium of the entry whose width and height the snapshot
/// gives (R7, DEC-15): what `<img>` `width` and `height` take.
pub(crate) fn media_size(index: &SiteIndex, entry_file: &str, src: &str) -> Option<(u32, u32)> {
    if publish::is_external(src) {
        return None;
    }
    let path = publish::resolve(entry_file, src)?;
    if !is_media(&path) || !index.files.contains(&path) {
        return None;
    }
    index.meta.get(&path)?.size()
}

/// The site path a page-relative `src` names from the page at logical
/// path `page` (`blog/a`): `None` for a URL, an absolute path or one that
/// climbs above the site root.
pub(crate) fn site_path(page: &str, src: &str) -> Option<String> {
    if publish::is_external(src) {
        return None;
    }
    let src = src.split(['#', '?']).next().unwrap_or_default();
    let src = publish::percent_decode(src)?;
    let mut segs: Vec<&str> = page.split('/').filter(|s| !s.is_empty()).collect();
    for seg in src.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segs.pop()?;
            }
            s => segs.push(s),
        }
    }
    Some(segs.join("/"))
}

/// The pixel size of picture `src` on the page of `entry` (R7, DEC-15;
/// phase 13): a medium of the entry ([`media_size`]), or an asset of a
/// module in its chain, published under `shared/m/<id>/<version>/`.
pub(crate) fn page_media_size(
    index: &SiteIndex,
    entry: &IndexedEntry,
    src: &str,
) -> Option<(u32, u32)> {
    if let Some(size) = media_size(index, &entry.file, src) {
        return Some(size);
    }
    let path = site_path(entry.path.as_str(), src)?;
    let (id, rest) = path.strip_prefix("shared/m/")?.split_once('/')?;
    let (version, asset) = rest.split_once('/')?;
    let module = index.effective(entry).ok()?.id.to_string();
    let chain = index.module_chain(&module).ok()?;
    let (key, _) = chain
        .into_iter()
        .find(|((i, v), _)| i == id && v == version)?;
    if !is_media(asset) {
        return None;
    }
    index.manifests.get(key)?.assets.get(asset)?.size()
}

/// The asset `path` of module `module_id` or its nearest ancestor that has
/// it (01 §2.4; requirement M5), with its copy.
fn module_asset<'a>(
    index: &'a SiteIndex,
    module_id: &str,
    reference: &str,
    path: &str,
) -> Result<(MediaCopy, &'a FileMeta), Box<Diagnostic>> {
    let shown = shown_code(reference);
    if model::SafePath::parse(path).is_err() {
        return Err(missing(format!(
            "{shown} isn't a path inside a module package"
        )));
    }
    if !is_media(path) {
        return Err(media_type(&shown));
    }
    let chain = index.module_chain(module_id)?;
    for (key, _) in chain {
        if let Some(meta) = index.manifests.get(key).and_then(|m| m.assets.get(path)) {
            let (id, version) = key;
            return Ok((
                MediaCopy {
                    source: format!("{MODULE_PREFIX}{id}@{version}/{path}"),
                    dest: format!("shared/m/{id}/{version}/{path}"),
                },
                meta,
            ));
        }
    }
    Err(missing(format!(
        "{shown}: neither {} nor a module it inherits from has this asset",
        shown_code(module_id)
    )))
}

/// `assets.resolve` for module `module_id` rendering `entry` (R6, R7,
/// requirement M5): the asset, and the copy that publishes it.
pub(crate) fn resolve(
    index: &SiteIndex,
    entry: &IndexedEntry,
    module_id: &str,
    reference: &str,
) -> Result<(Asset, MediaCopy), Box<Diagnostic>> {
    let page = entry.path.as_str();
    let (url, copy, meta) = if let Some(path) = reference.strip_prefix(MODULE_PREFIX) {
        let (copy, meta) = module_asset(index, module_id, reference, path)?;
        let up = page.split('/').filter(|s| !s.is_empty()).count();
        (
            percent_encode(&format!("{}{}", "../".repeat(up), copy.dest)),
            copy,
            meta,
        )
    } else {
        if publish::is_external(reference) {
            return Err(missing(format!(
                "{} is a URL or an absolute path, not a file next to the entry",
                shown_code(reference)
            )));
        }
        let m = entry_medium(index, entry, reference)?;
        let meta = m.meta.ok_or_else(|| {
            missing(format!(
                "{}: the snapshot gives no size or media type for {}",
                shown_code(reference),
                m.copy.source
            ))
        })?;
        (percent_encode(&m.rel), m.copy, meta)
    };
    Ok((
        Asset {
            url,
            mime: meta.mime.clone(),
            bytes: meta.bytes,
            width: meta.width,
            height: meta.height,
        },
        copy,
    ))
}

/// `build.copy-plan` for the published entry with ID `id` (R6,
/// requirement M5; 04 M8, M12(a)): its media, then `resolved`, what its
/// module resolved, sorted by `dest`; or every reason it can't be copied.
pub(crate) fn copy_plan(
    index: &SiteIndex,
    id: &str,
    resolved: Option<&BTreeSet<MediaCopy>>,
) -> Result<Vec<MediaCopy>, Vec<Diagnostic>> {
    publish_only(index, "the copy plan is made only from a publish snapshot")?;
    let entry = index.by_id(id).ok_or_else(|| {
        vec![rc_error(
            E_SNAPSHOT,
            format!(
                "no published entry with ID '{}' is loaded",
                crate::truncate_id(id)
            ),
        )]
    })?;
    let image = entry.header.as_ref().and_then(|h| h.image.as_deref());
    let mut seen = BTreeSet::new();
    let mut copies = Vec::new();
    let mut errors = Vec::new();
    let named = entry.media.iter().map(|m| (m.as_str(), None));
    for (dest, field) in named.chain(image.map(|i| (i, Some("image")))) {
        if publish::is_external(dest) || !seen.insert(dest) {
            continue;
        }
        match entry_medium(index, entry, dest) {
            Ok(m) => copies.push(m.copy),
            Err(d) => {
                let mut d = *d;
                if let Some(f) = field {
                    d = d.with_field(f);
                }
                errors.push(d);
            }
        }
    }
    copies.extend(resolved.into_iter().flatten().cloned());
    // Case-folded destination -> the copy that claimed it first, folded as
    // the host folds its output paths (`SafePath::folded`).
    let mut folded: BTreeMap<String, &MediaCopy> = BTreeMap::new();
    let mut plan: BTreeMap<&str, &str> = BTreeMap::new();
    for c in &copies {
        match folded.get(&model::fold(&c.dest)) {
            Some(first) if first.source != c.source => errors.push(rc_error(
                E_MEDIA_COLLISION,
                format!(
                    "{} and {} would both be published as {} (names are compared \
                     case-insensitively)",
                    first.source, c.source, first.dest
                ),
            )),
            Some(_) => {}
            None => {
                folded.insert(model::fold(&c.dest), c);
                plan.insert(&c.dest, &c.source);
            }
        }
    }
    if !errors.is_empty() {
        let eid = entry.header.as_ref().and_then(|h| h.id.clone());
        for d in &mut errors {
            d.entry.clone_from(&eid);
        }
        return Err(errors);
    }
    Ok(plan
        .into_iter()
        .map(|(dest, source)| MediaCopy {
            source: source.to_owned(),
            dest: dest.to_owned(),
        })
        .collect())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod image_tests;
