//! The GitHub token for apps whose repositories are private. The owner
//! pastes it on otto's page; otto checks it with GitHub and keeps it in a
//! file only otto can read, next to its database. After that nothing shows
//! it again: the API says only whether there is one. The install script
//! reads the same file to download a private app's releases.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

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

/// The saved token, if there is one, and the file it's kept in.
#[derive(Clone)]
pub struct TokenStore {
    path: Arc<PathBuf>,
    now: Arc<RwLock<Option<GithubToken>>>,
}

impl TokenStore {
    /// Reads the file if it's there. One that can't be read or doesn't hold
    /// a token counts as none, so otto still starts and the page asks again.
    pub fn open(path: &Path) -> Self {
        let token = match std::fs::read_to_string(path) {
            Ok(text) => GithubToken::new(&text)
                .inspect_err(|_| {
                    tracing::warn!(path = %path.display(), "the token file doesn't hold a GitHub token")
                })
                .ok(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "couldn't read the GitHub token");
                None
            }
        };
        Self {
            path: Arc::new(path.to_owned()),
            now: Arc::new(RwLock::new(token)),
        }
    }

    pub fn get(&self) -> Option<GithubToken> {
        self.now.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Keeps `token` in place of the one before. The file appears in one
    /// step, already private, so no one ever reads half of it.
    pub fn save(&self, token: GithubToken) -> anyhow::Result<()> {
        let mut now = self.now.write().unwrap_or_else(|e| e.into_inner());
        let new = self.path.with_extension("new");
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
            .and_then(|()| std::fs::rename(&new, &*self.path))
            .with_context(|| format!("writing {}", self.path.display()))?;
        *now = Some(token);
        Ok(())
    }

    pub fn remove(&self) -> anyhow::Result<()> {
        let mut now = self.now.write().unwrap_or_else(|e| e.into_inner());
        match std::fs::remove_file(&*self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("removing {}", self.path.display()));
            }
            _ => {}
        }
        *now = None;
        Ok(())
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
    fn keeps_the_token_in_a_private_file_until_its_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("github-token");
        let store = TokenStore::open(&path);
        assert!(store.get().is_none());
        store.save(GithubToken::new(TOKEN).unwrap()).unwrap();
        store
            .save(GithubToken::new("github_pat_abcdefghij").unwrap())
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "github_pat_abcdefghij\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(TokenStore::open(&path).get().is_some(), "after a restart");
        store.remove().unwrap();
        store.remove().unwrap();
        assert!(store.get().is_none() && !path.exists());

        std::fs::write(&path, "something else").unwrap();
        assert!(TokenStore::open(&path).get().is_none());
    }
}
