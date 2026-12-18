//! "Strip location and camera data" for one workspace image (DEC-14 D10,
//! DEC-19, 04 M12(b); phase 13 plan). Only a call changes the file: the
//! editor's API (phase 14) and its UI (phases 17 and 25) make that call
//! when the author asks. The build itself only reports
//! (`W-MEDIA-METADATA`).

use bytes::Bytes;
use media_meta::{Finding, StripOptions};
use model::{Diagnostic, SafePath};
use store::{Key, Precondition, Store};

use crate::codes::E_MEDIA_STRIP;
use crate::media::REFUSE_BYTES;
use crate::workspace::SOURCE_DIR;

/// Rewrites the image at repository path `path` (`_source/…`) without the
/// metadata `opts` removes, losslessly (media-meta keeps the coded image
/// and its orientation), and returns what is left, such as author credit
/// when it was kept. A file without such metadata isn't rewritten.
///
/// The write is conditional on the bytes read (ETag), so an edit made
/// meanwhile is never overwritten: that case is an error, to retry.
pub async fn strip_metadata(
    store: &dyn Store,
    path: &str,
    opts: StripOptions,
) -> Result<Vec<Finding>, Box<Diagnostic>> {
    let fail = |why: String| {
        Box::new(Diagnostic::error(
            E_MEDIA_STRIP,
            format!("{path}: photo details can't be stripped: {why}"),
        ))
    };
    let safe = SafePath::parse(path).map_err(|e| fail(e.to_string()))?;
    if !safe.as_str().starts_with(&format!("{SOURCE_DIR}/")) {
        return Err(fail("only files under _source/ are stripped".to_owned()));
    }
    let key =
        Key::parse(&format!("workspace/{}", safe.as_str())).map_err(|e| fail(e.to_string()))?;
    let Some(object) = store.get(&key).await.map_err(|e| fail(e.to_string()))? else {
        return Err(fail("there is no such file".to_owned()));
    };
    if object.meta.size >= REFUSE_BYTES {
        return Err(fail("the file is too large to publish anyway".to_owned()));
    }
    let stripped = media_meta::strip(&object.body, opts).map_err(|e| fail(e.to_string()))?;
    if stripped != object.body {
        let pre = object
            .meta
            .etag
            .map_or(Precondition::None, Precondition::IfMatch);
        store
            .put(&key, Bytes::from(stripped.clone()), pre)
            .await
            .map_err(|e| match e {
                store::Error::PreconditionFailed { .. } => {
                    fail("the file changed meanwhile; try again".to_owned())
                }
                e => fail(e.to_string()),
            })?;
    }
    media_meta::scan(&stripped).map_err(|e| fail(e.to_string()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use media_meta::FindingKind;
    use store::LocalFs;

    use super::*;

    const PHOTO: &[u8] = include_bytes!("../../../tests/sites/basic/_source/blog/photo.jpg");
    const CLEAN: &[u8] = include_bytes!("../../../tests/sites/basic/_source/blog/fig.png");

    async fn store_with(files: &[(&str, &[u8])]) -> (tempfile::TempDir, LocalFs) {
        let dir = tempfile::tempdir().unwrap();
        let s = LocalFs::open(dir.path().join("data")).unwrap();
        for (p, b) in files {
            let key = Key::parse(&format!("workspace/{p}")).unwrap();
            s.put(&key, Bytes::copy_from_slice(b), Precondition::None)
                .await
                .unwrap();
        }
        (dir, s)
    }

    async fn read(s: &LocalFs, p: &str) -> Bytes {
        let key = Key::parse(&format!("workspace/{p}")).unwrap();
        s.get(&key).await.unwrap().expect("there").body
    }

    /// D10, DEC-19, 04 M12(b): the photo loses its location, owner and
    /// camera details at the same length; author credit stays unless
    /// asked for.
    #[tokio::test]
    async fn d10_strip_rewrites_the_workspace_image() {
        let p = "_source/blog/photo.jpg";
        let (_d, s) = store_with(&[(p, PHOTO)]).await;
        let kinds = |f: &[Finding]| f.iter().map(|x| x.kind).collect::<Vec<_>>();
        assert!(kinds(&media_meta::scan(PHOTO).unwrap()).contains(&FindingKind::Location));
        let left = strip_metadata(&s, p, StripOptions::default())
            .await
            .unwrap();
        assert!(
            left.iter().all(|f| f.kind == FindingKind::AuthorCredit),
            "{left:?}"
        );
        let now = read(&s, p).await;
        assert_eq!(now.len(), PHOTO.len());
        assert_eq!(media_meta::scan(&now).unwrap(), left);
        let left = strip_metadata(
            &s,
            p,
            StripOptions {
                author_credit: true,
            },
        )
        .await
        .unwrap();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A clean image isn't rewritten; paths outside `_source/`, missing
    /// files and non-images are refused with `E-MEDIA-STRIP`.
    #[tokio::test]
    async fn d10_strip_leaves_clean_files_and_refuses_the_rest() {
        let (_d, s) = store_with(&[
            ("_source/fig.png", CLEAN),
            ("_source/notes.txt", b"text"),
            ("_site.png", CLEAN),
        ])
        .await;
        let key = Key::parse("workspace/_source/fig.png").unwrap();
        let before = s.get(&key).await.unwrap().unwrap().meta.etag;
        assert!(
            strip_metadata(&s, "_source/fig.png", StripOptions::default())
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(s.get(&key).await.unwrap().unwrap().meta.etag, before);
        for bad in [
            "_source/notes.txt",
            "_source/none.png",
            "_site.png",
            "_source/../x.png",
        ] {
            let e = strip_metadata(&s, bad, StripOptions::default())
                .await
                .unwrap_err();
            assert_eq!(e.code, E_MEDIA_STRIP, "{bad}");
        }
    }
}
