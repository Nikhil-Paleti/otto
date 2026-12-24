//! The apps otto deploys, and the names it accepts for them and their
//! releases. The install script on the server (deploy/otto-install) checks
//! the same rules again and knows where each app lives; otto only knows each
//! app's name and the GitHub repository its releases come from.
//!
//! Some are listed in otto's own setup. The rest were added on its page: the
//! install script wrote a file for each, which otto reads each time it needs
//! them, and can't change.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail, ensure};

/// One app: `slate`, released from `Nikhil-Paleti/slate`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct App {
    /// Its name in addresses, the API, the history and on the server.
    pub name: String,
    pub repo: String,
    /// What the page calls it: its name, unless the server's setup says
    /// otherwise.
    pub shown_name: String,
    /// Its repository is private, so otto reads it with a token.
    pub private: bool,
    /// The server can build it itself when there's no release yet.
    pub can_build: bool,
    /// What it was added as, if it was added on otto's page.
    pub added: Option<Added>,
}

/// What an app added on otto's page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Added {
    /// A static site.
    Site,
    /// A program with its own service, first installed by hand.
    App,
}

impl App {
    pub fn new(name: &str, repo: &str) -> Self {
        Self {
            name: name.into(),
            repo: repo.into(),
            shown_name: name.into(),
            private: false,
            can_build: false,
            added: None,
        }
    }

    /// An added app from the file the install script wrote for it, which has
    /// the app's name and holds lines like `repo=Nikhil-Paleti/blog`.
    fn read(file: &Path) -> anyhow::Result<Self> {
        let name = file.file_name().and_then(|n| n.to_str());
        let name = name.filter(|n| is_app_name(n)).context("not an app name")?;
        let text = std::fs::read_to_string(file)?;
        let value = |key: &str| {
            let mut lines = text.lines().filter_map(|l| l.split_once('='));
            let found = lines.find(|(k, _)| *k == key).map(|(_, v)| v);
            found.with_context(|| format!("no {key}"))
        };
        let repo = value("repo")?;
        ensure!(is_repo(repo), "{repo:?} isn't a GitHub owner/repo");
        let mut app = Self::new(name, repo);
        app.private = value("access")? != "public";
        app.added = Some(match value("kind")? {
            "site" => {
                // A site goes by its address.
                app.shown_name = value("at")?.into();
                app.can_build = true;
                Added::Site
            }
            _ => Added::App,
        });
        Ok(app)
    }
}

/// The apps otto deploys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apps {
    /// The ones in otto's setup, in its order.
    listed: Vec<App>,
    /// The folder with a file for each app added on otto's page.
    added: Option<PathBuf>,
}

impl Apps {
    /// Every app, in the order the page lists them: the ones in otto's setup,
    /// then the added ones by name.
    pub fn all(&self) -> Vec<App> {
        let mut all = self.listed.clone();
        let files = self
            .added
            .iter()
            .filter_map(|dir| std::fs::read_dir(dir).ok());
        let mut files: Vec<PathBuf> = files.flatten().flatten().map(|f| f.path()).collect();
        files.sort();
        for file in files {
            // A file being written starts with a dot.
            if file
                .file_name()
                .is_some_and(|n| n.as_encoded_bytes()[0] == b'.')
            {
                continue;
            }
            match App::read(&file) {
                Ok(app) if all.iter().all(|a| a.name != app.name) => all.push(app),
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(file = %file.display(), error = format!("{e:#}"), "left out an added app");
                }
            }
        }
        all
    }

    pub fn get(&self, name: &str) -> Option<App> {
        self.all().into_iter().find(|a| a.name == name)
    }

    /// Takes in the apps the install script wrote down in `dir`, too.
    pub fn with_added(mut self, dir: PathBuf) -> Self {
        self.added = Some(dir);
        self
    }

    /// Changes the listed apps with these names; one that isn't listed is an
    /// error.
    pub fn mark(mut self, names: &[String], change: impl Fn(&mut App)) -> anyhow::Result<Self> {
        for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            change(self.listed_mut(name)?);
        }
        Ok(self)
    }

    fn listed_mut(&mut self, name: &str) -> anyhow::Result<&mut App> {
        let app = self.listed.iter_mut().find(|a| a.name == name);
        app.with_context(|| format!("{name:?} isn't in OTTO_APPS"))
    }

    /// Calls apps something else on the page: `website=nikhilpaleti.com`.
    pub fn show_as(mut self, names: &[String]) -> anyhow::Result<Self> {
        for entry in names.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
            let Some((name, shown)) = entry.split_once('=') else {
                bail!("{entry:?} should look like name=the name to show");
            };
            let (name, shown) = (name.trim(), shown.trim());
            ensure!(
                (1..=64).contains(&shown.chars().count()) && !shown.contains(char::is_control),
                "{shown:?} isn't a name to show (1 to 64 characters)"
            );
            self.listed_mut(name)?.shown_name = shown.into();
        }
        Ok(self)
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
            apps.push(App::new(name, repo));
        }
        ensure!(!apps.is_empty(), "no apps listed");
        Ok(Apps {
            listed: apps,
            added: None,
        })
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

pub fn is_repo(s: &str) -> bool {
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
        assert_eq!(apps.all().len(), 2);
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
    fn shows_an_app_under_another_name() {
        let apps: Apps = "slate=a/slate,website=a/site".parse().unwrap();
        let shown = |names: &str| {
            let names: Vec<String> = names.split(',').map(str::to_owned).collect();
            apps.clone().show_as(&names)
        };
        let named = shown(" website = nikhilpaleti.com ,").unwrap();
        assert_eq!(named.get("website").unwrap().shown_name, "nikhilpaleti.com");
        assert_eq!(named.get("slate").unwrap().shown_name, "slate");
        assert!(named.get("nikhilpaleti.com").is_none());
        assert_eq!(shown("").unwrap(), apps);
        for bad in ["website", "website=", "kite=x", "website=a\nb"] {
            assert!(shown(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn marks_only_listed_apps() {
        let apps: Apps = "slate=a/slate,website=a/site".parse().unwrap();
        let names = |s: &str| [s.to_owned(), " ".to_owned()];
        let marked = apps
            .clone()
            .mark(&names(" website"), |a| a.private = true)
            .unwrap();
        assert!(marked.get("website").unwrap().private && !marked.get("slate").unwrap().private);
        assert!(apps.mark(&names("kite"), |_| {}).is_err());
    }

    #[test]
    fn takes_in_the_apps_the_script_wrote_down() {
        let dir = tempfile::tempdir().unwrap();
        let apps: Apps = "slate=a/slate".parse().unwrap();
        let apps = apps.with_added(dir.path().join("apps"));
        assert_eq!(apps.all().len(), 1, "none yet, and no folder");
        std::fs::create_dir(dir.path().join("apps")).unwrap();
        let write = |name: &str, text: &str| {
            std::fs::write(dir.path().join("apps").join(name), text).unwrap();
        };
        write("notes", "kind=app\nrepo=a/notes\nat=8004\naccess=public\n");
        write(
            "blog",
            "kind=site\nrepo=a/my.blog\nat=blog.example.com\naccess=private\n",
        );
        // Not one of these is an app to add.
        write("slate", "kind=app\nrepo=a/other\nat=8005\naccess=public\n");
        write(".new", "kind=app\n");
        write("half", "kind=site\nrepo=a/half\n");
        write(
            "bad",
            "kind=site\nrepo=../x\nat=x.example.com\naccess=public\n",
        );

        let all = apps.all();
        let names: Vec<_> = all.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["slate", "blog", "notes"]);
        assert_eq!(all[0].repo, "a/slate", "the one in otto's setup wins");
        assert_eq!(
            all[1],
            App {
                name: "blog".into(),
                repo: "a/my.blog".into(),
                shown_name: "blog.example.com".into(),
                private: true,
                can_build: true,
                added: Some(Added::Site),
            }
        );
        assert_eq!(
            all[2],
            App {
                added: Some(Added::App),
                ..App::new("notes", "a/notes")
            }
        );
        std::fs::remove_file(dir.path().join("apps/blog")).unwrap();
        assert!(apps.get("blog").is_none(), "gone at once");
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
