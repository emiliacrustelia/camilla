//! Commit composition and push with git2, as 02 §2.3–§2.4 design it:
//! the tree is built in memory on a freshly fetched parent, the token goes
//! through the credential callback (never a URL or argv, 04 M2), and the
//! lease is enforced in the push-negotiation callback (libgit2 has no
//! built-in `--force-with-lease`).

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use git2::{
    Cred, FetchOptions, Index, IndexEntry, IndexTime, Oid, PushOptions, RemoteCallbacks,
    Repository, Signature,
};
use secrecy::{ExposeSecret, SecretString};

use crate::log;

pub enum Lease {
    /// The branch must not exist on the remote.
    New,
    /// The remote branch must be at this commit.
    At(Oid),
    /// No check (plain force push).
    Any,
}

pub struct Spec<'a> {
    pub repo: &'a str,
    pub branch: &'a str,
    /// Parent branch to fetch and build on; `None` makes a root commit.
    pub parent: Option<&'a str>,
    /// Directory whose files are laid over the parent's tree.
    pub tree_dir: Option<&'a Path>,
    /// Extra `path=text` files.
    pub set: &'a [(String, String)],
    pub message: &'a str,
    pub author_name: &'a str,
    pub author_email: &'a str,
    pub lease: Lease,
}

fn callbacks<'a>(token: &'a SecretString) -> RemoteCallbacks<'a> {
    let mut cb = RemoteCallbacks::new();
    cb.credentials(move |_url, _user, _allowed| {
        Cred::userpass_plaintext("x-access-token", token.expose_secret())
    });
    cb
}

fn local_repo() -> Result<Repository, String> {
    let dir = log::out_dir().join("git");
    match Repository::open_bare(&dir) {
        Ok(r) => Ok(r),
        Err(_) => Repository::init_bare(&dir).map_err(|e| e.to_string()),
    }
}

fn add_dir(repo: &Repository, index: &mut Index, root: &Path, dir: &Path) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.path());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            add_dir(repo, index, root, &p)?;
        } else {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let data = fs::read(&p).map_err(|e| e.to_string())?;
            add_buf(repo, index, &rel, &data)?;
        }
    }
    Ok(())
}

fn add_buf(repo: &Repository, index: &mut Index, path: &str, data: &[u8]) -> Result<(), String> {
    let id = repo.blob(data).map_err(|e| format!("blob {path}: {e}"))?;
    let entry = IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: 0o100644,
        uid: 0,
        gid: 0,
        file_size: data.len() as u32,
        id,
        flags: 0,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    };
    index.add(&entry).map_err(|e| format!("add {path}: {e}"))
}

/// Fetches the parent, composes one commit and pushes it. Returns the new commit id.
pub fn compose_and_push(spec: &Spec, token: &SecretString) -> Result<Oid, String> {
    let repo = local_repo()?;
    // A path is a local bare repo (tests); anything else is OWNER/REPO on github.com.
    let url = if spec.repo.starts_with('/') {
        format!("file://{}", spec.repo)
    } else {
        format!("https://github.com/{}.git", spec.repo)
    };
    let mut remote = repo.remote_anonymous(&url).map_err(|e| e.to_string())?;

    let parent = match spec.parent {
        Some(p) => {
            let mut fo = FetchOptions::new();
            fo.remote_callbacks(callbacks(token));
            let refspec = format!("+refs/heads/{p}:refs/remotes/origin/{p}");
            remote
                .fetch(&[refspec.as_str()], Some(&mut fo), None)
                .map_err(|e| format!("fetch {p}: {e}"))?;
            let r = repo
                .find_reference(&format!("refs/remotes/origin/{p}"))
                .map_err(|e| e.to_string())?;
            let c = r.peel_to_commit().map_err(|e| e.to_string())?;
            log::line(&format!("fetched {p} at {}", c.id()));
            Some(c)
        }
        None => None,
    };

    let mut index = Index::new().map_err(|e| e.to_string())?;
    if let Some(c) = &parent {
        index
            .read_tree(&c.tree().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    if let Some(dir) = spec.tree_dir {
        add_dir(&repo, &mut index, dir, dir)?;
    }
    for (path, text) in spec.set {
        add_buf(&repo, &mut index, path, text.as_bytes())?;
    }
    let tree_id = index.write_tree_to(&repo).map_err(|e| e.to_string())?;
    let tree = repo.find_tree(tree_id).map_err(|e| e.to_string())?;
    let sig = Signature::now(spec.author_name, spec.author_email).map_err(|e| e.to_string())?;
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    let local_ref = format!("refs/spike/{}", spec.branch);
    let commit = repo
        .commit(None, &sig, &sig, spec.message, &tree, &parents)
        .map_err(|e| e.to_string())?;
    repo.reference(&local_ref, commit, true, "spike compose")
        .map_err(|e| e.to_string())?;
    log::line(&format!(
        "composed {commit} (tree {tree_id}) for {}",
        spec.branch
    ));

    // Lease check in push negotiation: `src` is the remote's current tip.
    let dst = format!("refs/heads/{}", spec.branch);
    let observed: RefCell<Option<Oid>> = RefCell::new(None);
    let lease_err: RefCell<Option<String>> = RefCell::new(None);
    let status: RefCell<Option<String>> = RefCell::new(None);
    let mut cb = callbacks(token);
    cb.push_negotiation(|updates| {
        for u in updates {
            if u.dst_refname() == Ok(dst.as_str()) {
                *observed.borrow_mut() = Some(u.src());
                let ok = match spec.lease {
                    Lease::New => u.src().is_zero(),
                    Lease::At(want) => u.src() == want,
                    Lease::Any => true,
                };
                if !ok {
                    *lease_err.borrow_mut() =
                        Some(format!("lease failed: remote {dst} is at {}", u.src()));
                    return Err(git2::Error::from_str("lease failed"));
                }
            }
        }
        Ok(())
    });
    cb.push_update_reference(|r, s| {
        *status.borrow_mut() = Some(format!("{r}: {}", s.unwrap_or("ok")));
        Ok(())
    });
    let mut po = PushOptions::new();
    po.remote_callbacks(cb);
    let refspec = format!("+{local_ref}:{dst}");
    let res = remote.push(&[refspec.as_str()], Some(&mut po));
    log::line(&format!(
        "push {dst}: remote tip before = {}",
        observed
            .borrow()
            .map(|o| o.to_string())
            .unwrap_or_else(|| "(not reported)".into())
    ));
    if let Some(e) = lease_err.borrow().as_ref() {
        log::line(e);
        return Err(e.clone());
    }
    res.map_err(|e| format!("push: {e}"))?;
    let st = status
        .borrow()
        .clone()
        .unwrap_or_else(|| "(no status)".into());
    log::line(&format!("push result: {st}"));
    if !st.ends_with(": ok") {
        return Err(format!("remote rejected: {st}"));
    }
    Ok(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec<'a>(
        remote: &'a str,
        set: &'a [(String, String)],
        parent: Option<&'a str>,
        lease: Lease,
    ) -> Spec<'a> {
        Spec {
            repo: remote,
            branch: "save/test",
            parent,
            tree_dir: None,
            set,
            message: "test",
            author_name: "tester",
            author_email: "tester@example.org",
            lease,
        }
    }

    /// 02 §2.4 step 2: the lease is enforced through push negotiation (M10's push-side twin).
    #[test]
    fn s06_force_with_lease_via_push_negotiation() {
        let dir = std::env::temp_dir().join(format!("gh-spike-remote-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Repository::init_bare(&dir).unwrap();
        let remote = dir.to_string_lossy().to_string();
        let token = SecretString::from("unused".to_string());
        let a = [("a.txt".to_string(), "one".to_string())];
        let b = [("a.txt".to_string(), "two".to_string())];
        let c = [("a.txt".to_string(), "three".to_string())];

        let first = compose_and_push(&spec(&remote, &a, None, Lease::New), &token).unwrap();
        // A second "new" push must fail: the branch exists now.
        assert!(compose_and_push(&spec(&remote, &b, None, Lease::New), &token).is_err());
        // A wrong expected tip must fail and leave the remote untouched.
        let wrong = Oid::from_str("1111111111111111111111111111111111111111").unwrap();
        assert!(compose_and_push(&spec(&remote, &b, None, Lease::At(wrong)), &token).is_err());
        let r = Repository::open_bare(&dir).unwrap();
        assert_eq!(
            r.find_reference("refs/heads/save/test").unwrap().target(),
            Some(first)
        );
        // The right expected tip force-pushes an unrelated commit.
        let second = compose_and_push(&spec(&remote, &c, None, Lease::At(first)), &token).unwrap();
        assert_eq!(
            r.find_reference("refs/heads/save/test").unwrap().target(),
            Some(second)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
