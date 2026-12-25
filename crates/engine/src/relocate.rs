//! Moving an entry with its media (R6, DEC-35, 01 §5.1; 04 M8): to another
//! address, back to its draft folder, into the kept deleted entries, and
//! from its draft folder to its first address.
//!
//! - **What goes along:** the files the entry shows ([`references`]). From a
//!   draft's folder every file goes, as they are all the draft's.
//! - **What stays too:** a file another entry could show, or the site's
//!   default image, is copied; any other is moved.
//! - **Clashes:** a file is never written over. The same bytes under the
//!   same name are used as they are; otherwise the moved file gets a number,
//!   and the [`Plan`] says which addresses in the entry change.
//! - **Order:** copy the media, write the entry, delete the old entry if it
//!   is still the version read, delete the old media. A step that fails
//!   before the old entry is gone undoes the ones before it, so there is
//!   always one whole entry. An error doesn't show that nothing happened, so
//!   the old entry is looked for before anything is undone: when it is gone,
//!   the copy is the entry, and when the store can't say, both stay. An old
//!   file that changed meanwhile stays.
//!
//! Every read and write is the store's, by [`Key`], which refuses links and
//! names that differ only in case (04 M8).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use bytes::Bytes;
use model::header_edit::{self, HeaderEditError};
use model::media_ref::{address_of, is_markdown, percent_decode, resolve};
use model::{EntryId, EntryLocation, EntryPath, excerpt_files, fold, in_drafts_folder};
use serde_json::Value;
use store::{ETag, Key, Precondition, Store};

use crate::media::{REFUSE_BYTES, mime};
use crate::workspace::SOURCE_DIR;

/// How many numbers a clashing file tries before the move is refused.
const MAX_NUMBER: u32 = 1000;

/// Why an entry can't be moved. Messages name files, never entry text.
#[derive(Debug)]
#[non_exhaustive]
pub enum MoveError {
    /// The store refused or failed a step.
    Store(store::Error),
    /// An entry is already there.
    Taken,
    /// The entry or a file changed while it was being moved.
    Changed(String),
    /// A file is over the size a site can hold (R7).
    TooLarge(String),
    /// No free name was found for a file.
    NoName(String),
    /// A file needs another name, and the entry has errors, so its
    /// addresses can't be changed.
    Unreadable(String),
    /// The entry's header or excerpts can't be changed in place.
    Edit(HeaderEditError),
}

impl fmt::Display for MoveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::Edit(e) => e.fmt(f),
            Self::Taken => f.write_str("there is an entry at the new place already"),
            Self::Changed(file) => write!(f, "{file} changed meanwhile; try again"),
            Self::TooLarge(file) => write!(f, "{file} is too large to move with the entry"),
            Self::NoName(file) => write!(
                f,
                "there is no free name for {file} next to the entry's new place"
            ),
            Self::Unreadable(file) => write!(
                f,
                "{file} needs another name, and the entry has errors; fix them first"
            ),
        }
    }
}

impl std::error::Error for MoveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(e) => Some(e),
            Self::Edit(e) => Some(e),
            _ => None,
        }
    }
}

impl From<store::Error> for MoveError {
    fn from(e: store::Error) -> Self {
        Self::Store(e)
    }
}

impl From<HeaderEditError> for MoveError {
    fn from(e: HeaderEditError) -> Self {
        Self::Edit(e)
    }
}

/// A move that failed, and the copies that are still there.
#[derive(Debug)]
pub struct Failed {
    /// Why it failed.
    pub why: MoveError,
    /// Copies that couldn't be taken back or, with `unsure`, weren't.
    pub left: Vec<Key>,
    /// The store couldn't say whether the original is gone, so the copy is
    /// kept: it may be the only one (04 M8).
    pub unsure: bool,
}

impl Failed {
    /// A failure after which the original is still there; `left` couldn't
    /// be taken back.
    pub fn undone(why: MoveError, left: Vec<Key>) -> Self {
        Self {
            why,
            left,
            unsure: false,
        }
    }
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.why.fmt(f)
    }
}

impl std::error::Error for Failed {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.why.source()
    }
}

impl From<MoveError> for Failed {
    fn from(why: MoveError) -> Self {
        Self::undone(why, Vec::new())
    }
}

/// A file that wasn't deleted, as far as the store can say.
#[derive(Debug)]
pub struct NotDeleted {
    /// The store's error.
    pub why: store::Error,
    /// The store can't say whether the file is still there.
    pub unsure: bool,
}

/// Deletes a file. An error of the store doesn't show that nothing happened:
/// it may come after the file is gone, for example when the folder can't be
/// synced. So the file is looked for, and one that is gone, by this step or
/// by someone else, counts as deleted (04 M8).
pub async fn delete(store: &dyn Store, key: &Key, pre: Precondition) -> Result<(), NotDeleted> {
    let Err(why) = store.delete(key, pre).await else {
        return Ok(());
    };
    match store.head(key).await {
        Ok(None) => Ok(()),
        Ok(Some(_)) => Err(NotDeleted { why, unsure: false }),
        Err(_) => Err(NotDeleted { why, unsure: true }),
    }
}

/// The addresses of the files an entry shows, from its model
/// (docs/dev/entry-model.md): its pictures in every part, the texts of its
/// header that can name a media file (`image`, and what a module may ask for),
/// and the files of its stored excerpts, as they are written.
pub fn references(model: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    pictures(model, &mut |src| {
        out.insert(src.to_owned());
        None
    });
    let text = |key: &str| model.get(key).and_then(Value::as_str);
    if let Some(names) = text("front_matter").and_then(|fm| header_edit::file_names(fm).ok()) {
        // Any text may equal a file's name; only media can be meant (R6).
        let path = |n: &str| n.split(['#', '?']).next().and_then(percent_decode);
        out.extend(
            names
                .into_iter()
                .filter(|n| path(n).is_some_and(|p| mime(&p).is_some())),
        );
    }
    if let Some(files) = text("excerpts").and_then(|x| excerpt_files::read(x).ok()) {
        out.extend(files);
    }
    out
}

/// Calls `each` with every picture's `src` in a model (`image` and
/// `picture` items, at any depth), and collects the new ones it returns.
fn pictures(v: &Value, each: &mut impl FnMut(&str) -> Option<String>) -> Option<Value> {
    match v {
        Value::Object(o) => {
            let picture = matches!(
                o.get("type").and_then(Value::as_str),
                Some("image" | "picture")
            );
            let mut new = None;
            for (k, x) in o {
                let changed = match x {
                    Value::String(src) if picture && k == "src" => each(src).map(Value::String),
                    x => pictures(x, each),
                };
                if let Some(x) = changed {
                    new.get_or_insert_with(|| o.clone()).insert(k.clone(), x);
                }
            }
            new.map(Value::Object)
        }
        Value::Array(a) => {
            let mut new = None;
            for (i, x) in a.iter().enumerate() {
                if let Some(x) = pictures(x, each)
                    && let Some(slot) = new.get_or_insert_with(|| a.clone()).get_mut(i)
                {
                    *slot = x;
                }
            }
            new.map(Value::Array)
        }
        _ => None,
    }
}

/// An entry and what it shows.
#[derive(Debug, Clone, Copy)]
pub struct Shows<'a> {
    /// Its file (`_source/…`).
    pub file: &'a str,
    /// Its text.
    pub source: &'a str,
    /// Its [`references`]; `None` when it has errors, so any file its text
    /// could name counts.
    pub references: Option<&'a BTreeSet<String>>,
}

/// The folder of a repository path.
fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(f, _)| f)
}

/// `file` relative to `folder`, if it is in it.
fn within<'f>(folder: &str, file: &'f str) -> Option<&'f str> {
    file.strip_prefix(folder)?.strip_prefix('/')
}

impl Shows<'_> {
    /// The address of `file`, a repository path, when the entry has errors
    /// and its text has that address.
    fn guessed(&self, file: &str) -> Vec<String> {
        within(folder(self.file), file)
            .map(|f| (f, address_of(f)))
            .filter(|(f, a)| self.source.contains(f) || self.source.contains(a.as_str()))
            .map(|(_, a)| a)
            .filter(|a| resolve(self.file, a).is_some())
            .into_iter()
            .collect()
    }

    /// Whether it has errors and may show `file`. Its text can spell the
    /// name in ways only render-core reads, so one word of it is enough.
    fn may_show(&self, file: &str) -> bool {
        if self.references.is_some() {
            return false;
        }
        let near = within(folder(self.file), file)
            .is_some_and(|f| resolve(self.file, &address_of(f)).is_some());
        let name = file.rsplit('/').next().unwrap_or(file);
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
        let word = stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .max_by_key(|w| w.len())
            .unwrap_or_default();
        near && self.source.contains(word)
    }
}

/// Where an entry goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// To an address.
    Address(EntryPath),
    /// To its folder in `_source/_drafts/`.
    Draft(EntryId),
    /// Into a folder of the store outside the workspace, where the entry is
    /// `entry.md` with its files beside it, as in a draft's folder.
    Kept(Key),
}

impl Place {
    /// The entry's file there.
    pub fn entry(&self) -> store::Result<Key> {
        let at = |l: EntryLocation| Key::parse(&format!("workspace/{}", l.source_file().as_str()));
        Ok(match self {
            Self::Address(p) => at(p.clone().into())?,
            Self::Draft(id) => at(EntryLocation::draft(id))?,
            Self::Kept(folder) => Key::parse(&format!("{}/entry.md", folder.as_str()))?,
        })
    }

    /// A file's names there, the wanted one first. At a top-level address
    /// only files right beside the entry can be shown, and none that starts
    /// with `_` (DEC-20 L5), so those of a subfolder move up.
    fn names(&self, file: &str) -> impl Iterator<Item = String> + use<> {
        let name = file.rsplit('/').next().unwrap_or(file);
        let flat = matches!(self, Self::Address(p) if p.segments().count() <= 1);
        let trimmed = name.trim_start_matches('_');
        let own = if flat && (trimmed.is_empty() || trimmed.starts_with('.')) {
            format!("file{trimmed}")
        } else if flat {
            trimmed.to_owned()
        } else {
            name.to_owned()
        };
        let nested = (!flat && file.contains('/')).then(|| file.to_owned());
        // A subfolder that clashes itself has no free name: beside the
        // entry there is one.
        nested
            .into_iter()
            .flat_map(|f| (1..=20).map(move |n| numbered(&f, n)))
            .chain((1..=MAX_NUMBER).map(move |n| numbered(&own, n)))
    }

    /// Whether a file of a draft's folder goes there. A Markdown file would
    /// become an entry of its own at an address, and be published (04
    /// M12(a)), so it stays in the draft's folder; so do hidden files.
    fn takes(&self, file: &str) -> bool {
        !matches!(self, Self::Address(_))
            || !(is_markdown(file) || file.split('/').any(|s| s.starts_with('.')))
    }
}

/// `img/fig.png` with the number 2 is `img/fig-2.png`; with 1 it is itself.
fn numbered(file: &str, n: u32) -> String {
    if n == 1 {
        return file.to_owned();
    }
    let at = file.rfind('/').map_or(0, |i| i + 1);
    match file.rfind('.').filter(|dot| *dot > at) {
        Some(dot) => {
            let (stem, ext) = file.split_at(dot);
            format!("{stem}-{n}{ext}")
        }
        None => format!("{file}-{n}"),
    }
}

/// One file that goes along.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Medium {
    /// Where it is.
    pub from: Key,
    /// Where it goes.
    pub to: Key,
    /// The version planned with.
    pub etag: ETag,
    /// Whether the same bytes are at `to` already.
    pub there: bool,
    /// Whether the file at `from` stays, as something else may use it.
    pub keep: bool,
}

/// What goes along, and what changes in the entry's text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// The files, by path.
    pub media: Vec<Medium>,
    /// The entry's addresses that change, each with the file's new path
    /// from the entry's new folder. Mostly empty.
    pub renamed: BTreeMap<String, String>,
}

/// The names in use in the folder an entry goes to, files and folders, by
/// their case-folded path from it (04 M8).
struct Names(BTreeMap<String, (String, bool)>);

impl Names {
    async fn read(store: &dyn Store, folder: &str) -> store::Result<Self> {
        let mut names = Self(BTreeMap::new());
        for m in store.list(&Key::parse(folder)?).await? {
            if let Some(file) = within(folder, m.key.as_str()) {
                names.add(file);
            }
        }
        Ok(names)
    }

    /// `file` and the folders it is in.
    fn add(&mut self, file: &str) {
        for (at, _) in file.match_indices('/') {
            let folder = file.get(..at).unwrap_or_default();
            self.0
                .entry(fold(folder))
                .or_insert_with(|| (folder.to_owned(), false));
        }
        self.0.insert(fold(file), (file.to_owned(), true));
    }

    /// Whether a file can have this name: no other name on the way is a
    /// file or differs only in case. The file itself may be there.
    fn allow(&self, file: &str) -> bool {
        let is = |path: &str, a_file: bool| {
            self.0
                .get(&fold(path))
                .is_none_or(|(name, is_file)| name == path && *is_file == a_file)
        };
        is(file, true)
            && file
                .match_indices('/')
                .all(|(at, _)| is(file.get(..at).unwrap_or_default(), false))
    }
}

/// The files of the site, as the planner needs them.
#[derive(Debug, Clone, Copy)]
pub struct Site<'a> {
    /// Every file under `_source/` that is no entry.
    pub files: &'a BTreeSet<&'a str>,
    /// Every other entry.
    pub others: &'a [Shows<'a>],
    /// The site's default image (`_source/…`).
    pub default_image: Option<&'a str>,
    /// Something that may use any of the files can't be read: the config, or
    /// an entry. Then every original stays.
    pub unsure: bool,
}

/// Plans the move of `entry` to `to`. Reads only sizes and versions.
///
/// An entry that comes back from the kept ones is in `kept`, the folder of
/// its [`Place::Kept`]; `entry` and `site` then name its files as those of
/// a draft, `_source/_drafts/<id>/…`.
pub async fn plan(
    store: &dyn Store,
    entry: Shows<'_>,
    kept: Option<&Key>,
    to: &Place,
    site: Site<'_>,
) -> Result<Plan, MoveError> {
    let from_folder = folder(entry.file);
    let from_store = match kept {
        Some(k) => k.as_str().to_owned(),
        None => format!("workspace/{from_folder}"),
    };
    let target = to.entry()?;
    let to_folder = folder(target.as_str()).to_owned();
    let mut plan = Plan::default();
    if to_folder == from_store {
        return Ok(plan);
    }
    // What the other entries show, once for all files (04 M9).
    let used: BTreeSet<String> = site
        .others
        .iter()
        .filter_map(|o| Some((o.file, o.references?)))
        .flat_map(|(file, refs)| refs.iter().filter_map(move |r| resolve(file, r)))
        .map(|f| fold(&f))
        .collect();
    let from_draft = in_drafts_folder(entry.file);
    // The entry's own addresses, by the file each names.
    let mut own: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for r in entry.references.into_iter().flatten() {
        if let Some(f) = resolve(entry.file, r) {
            own.entry(fold(&f)).or_default().push(r);
        }
    }
    let mut names = Names::read(store, &to_folder).await?;
    let mut given = BTreeSet::new();
    for file in site.files {
        let Some(name) = within(from_folder, file) else {
            continue;
        };
        let addresses = match entry.references {
            Some(_) => own
                .get(&fold(file))
                .map(|a| a.iter().map(|a| (*a).clone()).collect())
                .unwrap_or_default(),
            None => entry.guessed(file),
        };
        if !to.takes(name) || (addresses.is_empty() && !from_draft) || is_other_media(file) {
            continue;
        }
        let from = Key::parse(&format!("{from_store}/{name}")).map_err(store::Error::from)?;
        // Gone since the site was read: nothing to move.
        let Some(meta) = store.head(&from).await? else {
            continue;
        };
        if meta.size >= REFUSE_BYTES {
            return Err(MoveError::TooLarge((*file).to_owned()));
        }
        let Some(etag) = meta.etag else {
            return Err(MoveError::Changed((*file).to_owned()));
        };
        let mut found = None;
        for new in to.names(name) {
            let Ok(key) = Key::parse(&format!("{to_folder}/{new}")) else {
                continue;
            };
            if given.contains(&new) || !names.allow(&new) {
                continue;
            }
            match store.head(&key).await {
                Ok(None) => found = Some((new, key, false)),
                Ok(Some(m)) if m.etag.as_ref() == Some(&etag) => found = Some((new, key, true)),
                Ok(Some(_)) => continue,
                Err(e) => return Err(e.into()),
            }
            break;
        }
        let Some((new, key, there)) = found else {
            return Err(MoveError::NoName((*file).to_owned()));
        };
        names.add(&new);
        given.insert(new.clone());
        if new != name && !addresses.is_empty() {
            if entry.references.is_none() {
                return Err(MoveError::Unreadable((*file).to_owned()));
            }
            for a in &addresses {
                plan.renamed.insert(a.clone(), new.clone());
            }
        }
        plan.media.push(Medium {
            from,
            to: key,
            etag,
            there,
            keep: site.unsure
                || (entry.references.is_none() && !from_draft)
                || site.default_image.is_some_and(|d| fold(d) == fold(file))
                || used.contains(&fold(file))
                || site.others.iter().any(|o| o.may_show(file)),
        });
    }
    Ok(plan)
}

/// Whether `file` is a system file of the site, or an entry's: never moved
/// as media.
fn is_other_media(file: &str) -> bool {
    within(SOURCE_DIR, file).is_some_and(|f| f.starts_with("_site/"))
        || (is_markdown(file) && !in_drafts_folder(file))
}

impl Plan {
    /// Gives the renamed files their new addresses in the entry's `model`:
    /// its pictures, its header's `image` and its excerpts.
    pub fn rewrite(&self, model: &mut Value) -> Result<(), MoveError> {
        if self.renamed.is_empty() {
            return Ok(());
        }
        let new_address = |old: &str| {
            let file = self.renamed.get(old)?;
            let rest = old.find(['#', '?']).and_then(|at| old.get(at..));
            Some(format!("{}{}", address_of(file), rest.unwrap_or_default()))
        };
        if let Some(new) = pictures(model, &mut |src| new_address(src)) {
            *model = new;
        }
        let text = |m: &Value, key: &str| m.get(key).and_then(Value::as_str).map(str::to_owned);
        // The header holds addresses, as the pictures do; the excerpts plain
        // names.
        let names: BTreeMap<String, String> = self
            .renamed
            .keys()
            .filter_map(|old| Some((old.clone(), new_address(old)?)))
            .collect();
        if let Some(fm) = text(model, "front_matter") {
            model["front_matter"] = header_edit::rename_files(&fm, &names)?.into();
        }
        if let Some(excerpts) = text(model, "excerpts") {
            model["excerpts"] = excerpt_files::rename(&excerpts, &self.renamed)?.into();
        }
        Ok(())
    }
}

/// The entry's own file, and its text at the new place.
#[derive(Debug, Clone)]
pub struct EntryFile {
    /// Where it is.
    pub from: Key,
    /// The version read.
    pub etag: ETag,
    /// Where it goes.
    pub to: Key,
    /// Its text there.
    pub text: Bytes,
}

/// An entry whose copy is complete while the original is still there.
#[derive(Debug)]
#[must_use = "a copy is finished or undone"]
pub struct Copied {
    entry: EntryFile,
    media: Vec<Medium>,
    /// What was written, with its version.
    written: Vec<(Key, ETag)>,
    /// The new entry file's version.
    pub etag: ETag,
}

/// A finished move.
#[derive(Debug, PartialEq, Eq)]
pub struct Moved {
    /// The new entry file's version.
    pub etag: ETag,
    /// Old files that couldn't be deleted, or changed meanwhile. The entry
    /// no longer uses them.
    pub left: Vec<Key>,
}

fn changed(key: &Key) -> MoveError {
    let k = key.as_str();
    MoveError::Changed(k.strip_prefix("workspace/").unwrap_or(k).to_owned())
}

/// Writes a new file and adds it to `written`, also when the store reports
/// an error after the file is there: the caller takes back what it finds in
/// the list.
async fn write_new(
    store: &dyn Store,
    key: &Key,
    body: Bytes,
    written: &mut Vec<(Key, ETag)>,
) -> store::Result<ETag> {
    let e = match store
        .put(key, body.clone(), Precondition::IfNoneMatch)
        .await
    {
        Ok(etag) => {
            written.push((key.clone(), etag.clone()));
            return Ok(etag);
        }
        Err(e) => e,
    };
    let not_ours = matches!(
        e,
        store::Error::PreconditionFailed { .. } | store::Error::CaseCollision { .. }
    );
    if !not_ours
        && let Ok(Some(now)) = store.get(key).await
        && now.body == body
        && let Some(etag) = now.meta.etag
    {
        written.push((key.clone(), etag));
    }
    Err(e)
}

/// Copies one file and adds it to `written`.
async fn copy_one(
    store: &dyn Store,
    m: &Medium,
    written: &mut Vec<(Key, ETag)>,
) -> Result<(), MoveError> {
    if m.there {
        let now = store.head(&m.to).await?.and_then(|m| m.etag);
        return if now.as_ref() == Some(&m.etag) {
            Ok(())
        } else {
            Err(changed(&m.to))
        };
    }
    let object = store.get(&m.from).await?.ok_or_else(|| changed(&m.from))?;
    if object.meta.etag.as_ref() != Some(&m.etag) {
        return Err(changed(&m.from));
    }
    match write_new(store, &m.to, object.body, written).await {
        Ok(_) => Ok(()),
        Err(store::Error::PreconditionFailed { .. }) => Err(changed(&m.to)),
        Err(e) => Err(e.into()),
    }
}

/// Deletes what was written, the last first, if it is unchanged. Returns
/// what is still there.
async fn take_back(store: &dyn Store, written: Vec<(Key, ETag)>) -> Vec<Key> {
    let mut left = Vec::new();
    for (key, etag) in written.into_iter().rev() {
        if delete(store, &key, Precondition::IfMatch(etag))
            .await
            .is_err()
        {
            left.push(key);
        }
    }
    left
}

/// Copies the media and writes the entry at its new place; the original
/// stays. A failed step takes the earlier ones back.
pub async fn copy(
    store: &dyn Store,
    entry: EntryFile,
    media: Vec<Medium>,
) -> Result<Copied, Failed> {
    let mut written = Vec::new();
    let mut why = None;
    for m in &media {
        if let Err(e) = copy_one(store, m, &mut written).await {
            why = Some(e);
            break;
        }
    }
    let why = match why {
        Some(why) => why,
        None => match write_new(store, &entry.to, entry.text.clone(), &mut written).await {
            Ok(etag) => {
                return Ok(Copied {
                    entry,
                    media,
                    written,
                    etag,
                });
            }
            Err(store::Error::PreconditionFailed { .. } | store::Error::CaseCollision { .. }) => {
                MoveError::Taken
            }
            Err(e) => e.into(),
        },
    };
    Err(Failed::undone(why, take_back(store, written).await))
}

impl Copied {
    /// Deletes the original: the entry's file, if it is still the version
    /// read, then each file nothing else uses. The copy is taken back only
    /// when the original is certainly there: once it is gone, by this step
    /// or by someone else, the copy is the entry (04 M8).
    pub async fn finish(self, store: &dyn Store) -> Result<Moved, Failed> {
        let from = &self.entry.from;
        let old = Precondition::IfMatch(self.entry.etag.clone());
        if let Err(NotDeleted { why, unsure }) = delete(store, from, old).await {
            let why = match why {
                store::Error::PreconditionFailed { .. } => changed(from),
                e => e.into(),
            };
            return Err(if unsure {
                self.unsure(why)
            } else {
                Failed::undone(why, self.undo(store).await)
            });
        }
        let mut left = Vec::new();
        for m in self.media.into_iter().filter(|m| !m.keep) {
            let old = Precondition::IfMatch(m.etag);
            if delete(store, &m.from, old).await.is_err() {
                left.push(m.from);
            }
        }
        Ok(Moved {
            etag: self.etag,
            left,
        })
    }

    /// Leaves both: the caller removes the original itself. Returns the new
    /// entry file's version.
    pub fn keep(self) -> ETag {
        self.etag
    }

    /// The failure of a step after which the original may be gone: the copy
    /// stays.
    pub fn unsure(self, why: MoveError) -> Failed {
        Failed {
            why,
            left: self.written.into_iter().map(|(k, _)| k).collect(),
            unsure: true,
        }
    }

    /// Takes the copy back. Returns what is still there.
    pub async fn undo(self, store: &dyn Store) -> Vec<Key> {
        take_back(store, self.written).await
    }
}

/// Moves an entry with its media: [`copy`], then [`Copied::finish`].
pub async fn run(store: &dyn Store, entry: EntryFile, media: Vec<Medium>) -> Result<Moved, Failed> {
    copy(store, entry, media).await?.finish(store).await
}
