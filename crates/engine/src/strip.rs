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
    let missing = || fail("there is no such file".to_owned());
    let too_large = || fail("the file is too large to publish anyway".to_owned());
    // The size first, so a huge file is never read (04 M9).
    match store.head(&key).await.map_err(|e| fail(e.to_string()))? {
        None => return Err(missing()),
        Some(m) if m.size >= REFUSE_BYTES => return Err(too_large()),
        Some(_) => {}
    }
    let Some(object) = store.get(&key).await.map_err(|e| fail(e.to_string()))? else {
        return Err(missing());
    };
    if object.body.len() as u64 >= REFUSE_BYTES {
        return Err(too_large()); // it grew after `head`
    }
    let stripped = media_meta::strip(&object.body, opts).map_err(|e| fail(e.to_string()))?;
    if stripped != object.body {
        // Only over the bytes read, so an edit made meanwhile is never lost.
        let Some(etag) = object.meta.etag else {
            return Err(fail("the store gave no version to write over".to_owned()));
        };
        store
            .put(
                &key,
                Bytes::from(stripped.clone()),
                Precondition::IfMatch(etag),
            )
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

    use std::sync::atomic::{AtomicUsize, Ordering};

    use futures::stream::BoxStream;
    use media_meta::FindingKind;
    use store::{Change, ETag, LocalFs, Meta, Object};

    use super::*;

    const PHOTO: &[u8] = include_bytes!("../../../tests/sites/basic/_source/blog/photo.jpg");
    const CLEAN: &[u8] = include_bytes!("../../../tests/sites/basic/_source/blog/fig.png");

    /// A `LocalFs` that counts reads and writes, and can play an editor
    /// saving other bytes right after each `get`.
    struct Watched {
        inner: LocalFs,
        gets: AtomicUsize,
        puts: AtomicUsize,
        edit_after_get: Option<&'static [u8]>,
    }

    #[async_trait::async_trait]
    impl Store for Watched {
        async fn get(&self, key: &Key) -> store::Result<Option<Object>> {
            self.gets.fetch_add(1, Ordering::SeqCst);
            let got = self.inner.get(key).await?;
            if let Some(edit) = self.edit_after_get {
                self.inner
                    .put(key, Bytes::from_static(edit), Precondition::None)
                    .await?;
            }
            Ok(got)
        }
        async fn head(&self, key: &Key) -> store::Result<Option<Meta>> {
            self.inner.head(key).await
        }
        async fn put(&self, key: &Key, body: Bytes, pre: Precondition) -> store::Result<ETag> {
            self.puts.fetch_add(1, Ordering::SeqCst);
            self.inner.put(key, body, pre).await
        }
        async fn delete(&self, key: &Key, pre: Precondition) -> store::Result<()> {
            self.inner.delete(key, pre).await
        }
        async fn list(&self, prefix: &Key) -> store::Result<Vec<Meta>> {
            self.inner.list(prefix).await
        }
        fn watch(&self, prefix: &Key) -> BoxStream<'static, Change> {
            self.inner.watch(prefix)
        }
    }

    async fn store_with(
        files: &[(&str, &[u8])],
        edit_after_get: Option<&'static [u8]>,
    ) -> (tempfile::TempDir, Watched) {
        let dir = tempfile::tempdir().unwrap();
        let inner = LocalFs::open(dir.path().join("data")).unwrap();
        for (p, b) in files {
            let key = Key::parse(&format!("workspace/{p}")).unwrap();
            inner
                .put(&key, Bytes::copy_from_slice(b), Precondition::None)
                .await
                .unwrap();
        }
        let s = Watched {
            inner,
            gets: AtomicUsize::new(0),
            puts: AtomicUsize::new(0),
            edit_after_get,
        };
        (dir, s)
    }

    async fn read(s: &Watched, p: &str) -> Bytes {
        let key = Key::parse(&format!("workspace/{p}")).unwrap();
        s.inner.get(&key).await.unwrap().expect("there").body
    }

    /// D10, DEC-19, 04 M12(b): the photo loses its location, owner and
    /// camera details at the same length; author credit stays unless
    /// asked for.
    #[tokio::test]
    async fn d10_strip_rewrites_the_workspace_image() {
        let p = "_source/blog/photo.jpg";
        let (_d, s) = store_with(&[(p, PHOTO)], None).await;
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
        assert_eq!(s.puts.load(Ordering::SeqCst), 2);
    }

    /// A clean image isn't written at all; paths outside `_source/`,
    /// missing files and non-images are refused with `E-MEDIA-STRIP`.
    #[tokio::test]
    async fn d10_strip_leaves_clean_files_and_refuses_the_rest() {
        let (_d, s) = store_with(
            &[
                ("_source/fig.png", CLEAN),
                ("_source/notes.txt", b"text"),
                ("_site.png", CLEAN),
            ],
            None,
        )
        .await;
        let left = strip_metadata(&s, "_source/fig.png", StripOptions::default())
            .await
            .unwrap();
        assert!(left.is_empty());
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
        assert_eq!(s.puts.load(Ordering::SeqCst), 0);
    }

    /// No lost update: when the file changes between the read and the
    /// write, the strip fails and the newer bytes stay.
    #[tokio::test]
    async fn d10_strip_never_overwrites_a_newer_edit() {
        const EDIT: &[u8] = b"newer bytes the author saved";
        let p = "_source/blog/photo.jpg";
        let (_d, s) = store_with(&[(p, PHOTO)], Some(EDIT)).await;
        let e = strip_metadata(&s, p, StripOptions::default())
            .await
            .unwrap_err();
        assert_eq!(e.code, E_MEDIA_STRIP);
        assert!(e.message.contains("changed meanwhile"), "{e:?}");
        assert_eq!(&read(&s, p).await[..], EDIT);
    }

    /// 04 M9: a file of 100 MiB or more is refused from its size, and its
    /// bytes are never loaded.
    #[tokio::test]
    async fn m9_strip_refuses_a_huge_file_unread() {
        let (d, s) = store_with(&[("_source/small.jpg", PHOTO)], None).await;
        let big = d.path().join("data/workspace/_source/big.jpg");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(REFUSE_BYTES)
            .unwrap();
        let e = strip_metadata(&s, "_source/big.jpg", StripOptions::default())
            .await
            .unwrap_err();
        assert!(e.message.contains("too large"), "{e:?}");
        assert_eq!(s.gets.load(Ordering::SeqCst), 0);
    }
}
