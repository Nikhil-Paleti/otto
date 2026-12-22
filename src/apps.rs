//! The apps otto deploys, and the names it accepts for them and their
//! releases. The install script on the server (deploy/otto-install) checks
//! the same rules again and knows where each app lives; otto only knows each
//! app's name and the GitHub repository its releases come from.

use anyhow::{bail, ensure};

/// One app: `slate`, released from `Nikhil-Paleti/slate`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct App {
    pub name: String,
    pub repo: String,
}

/// The apps, in the order the page lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apps(pub Vec<App>);

impl Apps {
    pub fn get(&self, name: &str) -> Option<&App> {
        self.0.iter().find(|a| a.name == name)
    }
}

impl std::str::FromStr for Apps {
    type Err = anyhow::Error;

    /// `slate=Nikhil-Paleti/slate,kite=Nikhil-Paleti/kite`.
    fn from_str(s: &str) -> anyhow::Result<Self> {
        let mut apps: Vec<App> = Vec::new();
        for entry in s.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let Some((name, repo)) = entry.split_once('=') else {
                bail!("{entry:?} should look like name=owner/repo");
            };
            let (name, repo) = (name.trim(), repo.trim());
            ensure!(
                is_app_name(name),
                "{name:?} isn't an app name (a-z, 0-9, -)"
            );
            ensure!(is_repo(repo), "{repo:?} isn't a GitHub owner/repo");
            ensure!(
                apps.iter().all(|a| a.name != name),
                "{name} is listed twice"
            );
            apps.push(App {
                name: name.into(),
                repo: repo.into(),
            });
        }
        ensure!(!apps.is_empty(), "no apps listed");
        Ok(Apps(apps))
    }
}

/// `slate`, `kite`: a lowercase letter, then lowercase letters, digits and
/// dashes, 32 at most.
pub fn is_app_name(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 32
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_repo(s: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    matches!(s.split_once('/'), Some((owner, name)) if part(owner) && part(name))
}

/// A release tag otto deploys: `main-` and the commit's hash, 7 to 40
/// lowercase hex digits. The release workflows make exactly these.
pub fn is_release_tag(s: &str) -> bool {
    s.strip_prefix("main-").is_some_and(|hash| {
        (7..=40).contains(&hash.len())
            && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The release file otto installs for an app that's a program; its checksum
/// is beside it, named the same with `.sha256`.
pub fn asset_name(app: &str) -> String {
    format!("{app}-x86_64-linux-musl")
}

/// The release file for a static site: its built files in one archive, with
/// a checksum beside it too.
pub fn site_asset_name(app: &str) -> String {
    format!("{app}.tar.gz")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_app_list() {
        let apps: Apps = " slate=Nikhil-Paleti/slate , kite=Nikhil-Paleti/kite,"
            .parse()
            .unwrap();
        assert_eq!(apps.0.len(), 2);
        assert_eq!(apps.get("kite").unwrap().repo, "Nikhil-Paleti/kite");
        assert!(apps.get("tessera").is_none());
        for bad in [
            "",
            "slate",
            "Slate=a/b",
            "slate=a",
            "slate=a/b/c",
            "slate=../b",
            "slate=a/b,slate=a/c",
            "sl ate=a/b",
            "-x=a/b",
        ] {
            assert!(bad.parse::<Apps>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn release_tags_are_main_and_a_hash() {
        for ok in [
            "main-90aac0b",
            "main-d89888c0d89888c0d89888c0d89888c0d89888c0",
        ] {
            assert!(is_release_tag(ok), "{ok}");
        }
        for bad in [
            "main-90aac0",
            "main-90AAC0B",
            "v1.0.0",
            "main-90aac0b/../x",
            "main-90aac0b ",
            "main-",
            "cli-v0.1.0",
            "main-90aac0bz",
        ] {
            assert!(!is_release_tag(bad), "{bad:?}");
        }
    }
}
