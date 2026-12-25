//! The GitHub tokens otto keeps: one for each app whose repository is private,
//! to read it, and one that starts builds on GitHub.
//!
//! The owner pastes each one on otto's page; otto checks it with GitHub and
//! keeps it in a file only otto can read, next to its database. After that
//! nothing shows it again: the API says only whether there is one.
//!
//! A private app's is in `github-token-website`, for website. The install
//! script reads the same file to download the app's releases.
//!
//! An otto from before kept one token for all of them in `github-token`. An
//! app with none of its own still uses that. The first time a token is saved
//! or removed, each such app gets a copy of its own and that file goes.
//!
//! The one that starts builds is in `github-build-token`, for every app the
//! owner picked on GitHub, and nothing but otto reads it.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, ensure};
use axum::http::HeaderValue;

/// How GitHub's fine-grained tokens start. otto takes no other kind: a
/// classic token can't be held to one repository or to reading.
const PREFIX: &str = "github_pat_";
const MAX_LEN: usize = 255;

/// A token, with no `Debug` and nothing that prints it.
#[derive(Clone)]
pub struct GithubToken(String);

impl GithubToken {
    pub fn new(token: &str) -> anyhow::Result<Self> {
        let token = token.trim();
        ensure!(
            token.starts_with(PREFIX),
            "otto takes only a fine-grained token, which starts with {PREFIX}"
        );
        ensure!(
            (PREFIX.len() + 10..=MAX_LEN).contains(&token.len())
                && token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_'),
            "that isn't a whole GitHub token; copy it again"
        );
        Ok(Self(token.to_owned()))
    }

    /// The `Authorization` header to send GitHub, marked so logs can't
    /// print it.
    pub fn header(&self) -> HeaderValue {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", self.0))
            .expect("a token is letters, digits and _");
        value.set_sensitive(true);
        value
    }
}

/// The saved tokens, and where they're kept.
#[derive(Clone)]
pub struct Tokens {
    /// The shared token's file; an app's own is this name, `-`, and the app.
    path: Arc<PathBuf>,
    /// The apps that use the shared token while they have none of their own.
    sharing: Arc<HashSet<String>>,
    /// Held while the files are read or changed.
    files: Arc<Mutex<()>>,
}

impl Tokens {
    pub fn open(path: &Path, sharing: HashSet<String>) -> Self {
        Self {
            path: Arc::new(path.to_owned()),
            sharing: Arc::new(sharing),
            files: Arc::default(),
        }
    }

    /// `app`'s token, read from its file. One that can't be read or doesn't
    /// hold a token counts as none, and not as the shared one, just as the
    /// install script sees it; the page asks again.
    pub fn get(&self, app: &str) -> Option<GithubToken> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        match read(&own_path(&self.path, app)) {
            Some(own) => own,
            None if self.sharing.contains(app) => read(&self.path).flatten(),
            None => None,
        }
    }

    /// Keeps `token` for `app` in place of the one before.
    pub fn save(&self, app: &str, token: GithubToken) -> anyhow::Result<()> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        self.split_shared()?;
        write(&own_path(&self.path, app), &token)
    }

    /// Forgets `app`'s token. Other apps keep theirs.
    pub fn remove(&self, app: &str) -> anyhow::Result<()> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        self.split_shared()?;
        delete(&own_path(&self.path, app))
    }

    /// The token that starts builds on GitHub.
    pub fn build(&self) -> Option<GithubToken> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        read(&self.build_path()).flatten()
    }

    pub fn save_build(&self, token: GithubToken) -> anyhow::Result<()> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        write(&self.build_path(), &token)
    }

    pub fn remove_build(&self) -> anyhow::Result<()> {
        let _held = self.files.lock().unwrap_or_else(|e| e.into_inner());
        delete(&self.build_path())
    }

    fn build_path(&self) -> PathBuf {
        self.path.with_file_name("github-build-token")
    }

    /// Gives every app that uses the shared token a copy of its own, then
    /// deletes the shared file.
    fn split_shared(&self) -> anyhow::Result<()> {
        if let Some(shared) = read(&self.path).flatten() {
            for app in self.sharing.iter() {
                let own = own_path(&self.path, app);
                if read(&own).is_none() {
                    write(&own, &shared)?;
                }
            }
        }
        delete(&self.path)
    }
}

/// The file with `app`'s own token. An app's name is letters, digits and `-`.
fn own_path(shared: &Path, app: &str) -> PathBuf {
    let mut path = shared.as_os_str().to_owned();
    path.push("-");
    path.push(app);
    path.into()
}

/// What a token file holds: `None` when there's no such file.
fn read(path: &Path) -> Option<Option<GithubToken>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(
            GithubToken::new(&text)
                .inspect_err(|_| {
                    tracing::warn!(path = %path.display(), "the token file doesn't hold a GitHub token")
                })
                .ok(),
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "couldn't read the GitHub token");
            Some(None)
        }
    }
}

/// The file appears in one step, already private, so no one ever reads half
/// of it.
fn write(path: &Path, token: &GithubToken) -> anyhow::Result<()> {
    let new = path.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&new)
        .and_then(|mut f| {
            writeln!(f, "{}", token.0)?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&new, path))
        .with_context(|| format!("writing {}", path.display()))
}

fn delete(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "github_pat_0123456789";

    #[test]
    fn takes_only_whole_fine_grained_tokens() {
        assert!(GithubToken::new(&format!(" {TOKEN}\n")).is_ok());
        let long = format!("github_pat_{}", "a".repeat(300));
        for bad in [
            "",
            "ghp_0123456789012345678901234567890123456789",
            "github_pat_",
            "github_pat_0123456789 x",
            "github_pat_0123456789\nx",
            &long,
        ] {
            let Err(e) = GithubToken::new(bad) else {
                panic!("{bad:?} was taken")
            };
            assert!(bad.is_empty() || !e.to_string().contains(bad), "{e}");
        }
        assert!(!format!("{:?}", GithubToken::new(TOKEN).unwrap().header()).contains(TOKEN));
    }

    #[test]
    fn keeps_the_build_token_apart_from_the_apps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github-token");
        let tokens = open(&path);
        tokens.save_build(GithubToken::new(TOKEN).unwrap()).unwrap();
        assert!(tokens.get("website").is_none(), "it reads no private app");
        let file = dir.path().join("github-build-token");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(open(&path).build().is_some(), "after a restart");
        tokens.remove("website").unwrap();
        assert!(tokens.build().is_some(), "goes only when it's removed");
        tokens.remove_build().unwrap();
        assert!(tokens.build().is_none() && !file.exists());
    }

    fn open(path: &Path) -> Tokens {
        Tokens::open(path, ["website".to_owned(), "notes".to_owned()].into())
    }

    fn sent(tokens: &Tokens, app: &str) -> Option<String> {
        let header = tokens.get(app)?.header();
        Some(header.to_str().unwrap()["Bearer ".len()..].to_owned())
    }

    #[test]
    fn keeps_each_apps_token_in_a_private_file_until_its_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github-token");
        let tokens = open(&path);
        assert!(tokens.get("website").is_none());
        for t in [TOKEN, "github_pat_abcdefghij"] {
            tokens
                .save("website", GithubToken::new(t).unwrap())
                .unwrap();
        }
        let file = dir.path().join("github-token-website");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "github_pat_abcdefghij\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(tokens.get("notes").is_none(), "only website's");
        assert!(open(&path).get("website").is_some(), "after a restart");
        tokens.remove("website").unwrap();
        tokens.remove("website").unwrap();
        assert!(tokens.get("website").is_none() && !file.exists());

        std::fs::write(&file, "something else").unwrap();
        assert!(open(&path).get("website").is_none());
    }

    #[test]
    fn the_shared_token_from_before_becomes_each_apps_own() {
        const NEW: &str = "github_pat_abcdefghij";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github-token");
        std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
        let tokens = open(&path);
        assert_eq!(sent(&tokens, "website").unwrap(), TOKEN);
        assert_eq!(sent(&tokens, "notes").unwrap(), TOKEN);
        assert!(tokens.get("slate").is_none(), "slate never shared it");
        assert!(path.exists(), "nothing moves until one changes");

        tokens
            .save("website", GithubToken::new(NEW).unwrap())
            .unwrap();
        assert!(!path.exists());
        for tokens in [&tokens, &open(&path)] {
            assert_eq!(sent(tokens, "website").unwrap(), NEW);
            assert_eq!(sent(tokens, "notes").unwrap(), TOKEN);
        }

        std::fs::remove_file(dir.path().join("github-token-notes")).unwrap();
        std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
        let tokens = open(&path);
        tokens.remove("notes").unwrap();
        assert!(tokens.get("notes").is_none(), "removed means removed");
        assert!(open(&path).get("notes").is_none());
        assert_eq!(sent(&tokens, "website").unwrap(), NEW);
    }

    #[test]
    fn a_broken_file_of_its_own_doesnt_fall_back_to_the_shared_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github-token");
        std::fs::write(&path, format!("{TOKEN}\n")).unwrap();
        std::fs::write(dir.path().join("github-token-website"), "oops").unwrap();
        assert!(open(&path).get("website").is_none());
    }
}
