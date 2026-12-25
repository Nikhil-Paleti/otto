use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::Parser;
use tracing_subscriber::EnvFilter;

/// otto: one button to deploy an app's latest GitHub release to this server.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Address to listen on: loopback only, with Caddy on the same machine.
    #[arg(long, env = "OTTO_ADDR", default_value = "127.0.0.1:8003")]
    addr: SocketAddr,

    /// Path to otto's SQLite database (deploy history). Created if missing.
    #[arg(long, env = "OTTO_DB", default_value = "otto.db")]
    db: PathBuf,

    /// The apps otto deploys and the GitHub repository each one's releases
    /// come from, in the order the page lists them. Each name must also be
    /// one the install script knows.
    #[arg(
        long,
        env = "OTTO_APPS",
        default_value = "slate=Nikhil-Paleti/slate,kite=Nikhil-Paleti/kite,otto=Nikhil-Paleti/otto"
    )]
    apps: otto::apps::Apps,

    /// What otto's page calls an app, where that isn't its name:
    /// `website=nikhilpaleti.com`, comma-separated.
    #[arg(long, env = "OTTO_SHOWN_NAMES", value_delimiter = ',')]
    shown_names: Vec<String>,

    /// The install command, split on spaces. otto adds the app's name, the
    /// release tag and a run id, and nothing else.
    #[arg(
        long,
        env = "OTTO_INSTALL",
        default_value = "/usr/bin/sudo -n /usr/local/sbin/otto-install"
    )]
    install: String,

    /// Where the install script records what each app runs
    /// (`<dir>/<app>/current`), each run's log and result
    /// (`<dir>/runs/<run>/`) and the apps added on otto's page
    /// (`<dir>/apps/<app>`).
    #[arg(long, env = "OTTO_STATE_DIR", default_value = "/var/lib/otto-install")]
    state_dir: PathBuf,

    /// Minutes between asking GitHub for new releases, until the owner sets
    /// that on otto's page.
    #[arg(long, env = "OTTO_CHECK_MINUTES", default_value_t = 10)]
    check_minutes: u64,

    /// GitHub's API. Only worth changing to test against a stand-in.
    #[arg(long, env = "OTTO_GITHUB_API", default_value = otto::releases::GITHUB_API)]
    github_api: String,

    /// The apps whose repositories are private, by name, comma-separated.
    /// otto reads each one's releases with a GitHub token of its own, which
    /// the owner saves on otto's page.
    #[arg(long, env = "OTTO_PRIVATE_APPS", value_delimiter = ',')]
    private_apps: Vec<String>,

    /// The apps the server may build itself when there's no release yet, by
    /// name, comma-separated. The install script has its own list.
    #[arg(long, env = "OTTO_BUILD_APPS", value_delimiter = ',')]
    build_apps: Vec<String>,

    /// Where otto keeps those tokens: this name, `-`, and the app. Default:
    /// `github-token` next to the database, where the install script looks.
    #[arg(long, env = "OTTO_GITHUB_TOKEN_FILE", value_name = "PATH")]
    github_token_file: Option<PathBuf>,

    /// Minutes otto waits for one deploy's result, until the owner sets that
    /// on otto's page. A little longer than the install's own limit (15
    /// minutes), so its result arrives first.
    #[arg(long, env = "OTTO_DEPLOY_TIMEOUT_MINUTES", default_value_t = 17)]
    deploy_timeout_minutes: u64,

    /// File holding the secret the proxy sends in `X-Otto-Proxy-Secret`:
    /// one line, or two while you rotate it. Must be `chmod 600`. Make one
    /// with `openssl rand -hex 32`.
    #[arg(long, env = "OTTO_PROXY_SECRET_FILE", value_name = "PATH")]
    proxy_secret_file: Option<PathBuf>,

    /// The one person otto serves, exactly as the proxy names them.
    #[arg(long, env = "OTTO_OWNER", value_name = "USER")]
    owner: Option<String>,

    /// The header the proxy names the signed-in person in.
    #[arg(long, env = "OTTO_USER_HEADER", default_value = "X-Tessera-User")]
    user_header: String,

    /// The header the proxy says how the person signed in. Only `session`
    /// (a browser) gets in: deploys come from a person, not an agent's token.
    #[arg(long, env = "OTTO_VIA_HEADER", default_value = "X-Tessera-Via")]
    via_header: String,

    /// Where the web app's Sign out goes: the login service's sign-out page.
    #[arg(long, env = "OTTO_SIGN_OUT_URL", value_name = "URL")]
    sign_out_url: Option<otto::web::PageUrl>,

    /// The login service's admin page, where the owner chooses which AI apps
    /// can sign in. Settings links to it.
    #[arg(long, env = "OTTO_LOGIN_ADMIN_URL", value_name = "URL")]
    login_admin_url: Option<otto::web::PageUrl>,

    /// Local development: skip login and treat every request as this user.
    /// Debug builds only; a release build has no such mode.
    #[cfg(debug_assertions)]
    #[arg(long, env = "OTTO_DEV", value_name = "USER")]
    dev: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    anyhow::ensure!(
        args.addr.ip().is_loopback(),
        "OTTO_ADDR {} can be reached from other machines; otto listens on loopback \
         (127.0.0.1) only, with Caddy in front",
        args.addr
    );
    let auth = match dev_mode(&args)? {
        Some(auth) => auth,
        None => {
            let path = args.proxy_secret_file.as_deref().context(
                "set OTTO_PROXY_SECRET_FILE: otto refuses to start without the proxy's secret",
            )?;
            let owner = args
                .owner
                .as_deref()
                .map(str::trim)
                .filter(|o| !o.is_empty())
                .context("set OTTO_OWNER to the user the proxy names you as")?;
            otto::auth::Auth::Proxy {
                secrets: otto::auth::ProxySecrets::from_file(path)?,
                owner: owner.into(),
                headers: otto::auth::IdentityHeaders::new(
                    &args.user_header,
                    Some(&args.via_header),
                )?,
            }
        }
    };
    let install: Vec<String> = args.install.split_whitespace().map(str::to_owned).collect();
    anyhow::ensure!(!install.is_empty(), "OTTO_INSTALL is empty");

    let db = otto::db::Db::open(&args.db)?;
    let settings = otto::settings::SettingsStore::open(
        db.clone(),
        otto::settings::Settings {
            check_minutes: args.check_minutes.max(1),
            deploy_wait_minutes: args.deploy_timeout_minutes.max(1),
            ..Default::default()
        },
    )
    .await?;
    let deployer = otto::deploy::Deployer::new(db, install, args.state_dir.clone(), {
        let settings = settings.clone();
        move || Duration::from_secs(settings.get().deploy_wait_minutes * 60)
    });
    let (resumed, interrupted) = deployer.resume().await?;
    if resumed > 0 {
        tracing::info!(
            resumed,
            "picked up the deploy that was running when otto stopped"
        );
    }
    if interrupted > 0 {
        tracing::warn!(interrupted, "deploys were running when otto last stopped");
    }
    let apps = args
        .apps
        .clone()
        .show_as(&args.shown_names)
        .context("OTTO_SHOWN_NAMES")?
        .mark(&args.private_apps, |app| app.private = true)
        .context("OTTO_PRIVATE_APPS")?
        .mark(&args.build_apps, |app| app.can_build = true)
        .context("OTTO_BUILD_APPS")?;
    let path = args
        .github_token_file
        .clone()
        .unwrap_or_else(|| args.db.with_file_name("github-token"));
    let private = apps.all().into_iter().filter(|app| app.private);
    let sharing = private.map(|app| app.name).collect();
    let releases = otto::releases::Releases::new(otto::http_client()?, &args.github_api)
        .with_tokens(otto::token::Tokens::open(&path, sharing));
    let apps = apps.with_added(args.state_dir.join("apps"));
    releases.spawn_poller(apps.clone(), settings.clone());
    let builds = otto::building::Builds::new(releases.clone(), deployer.clone());
    let building = builds.resume(&apps).await?;
    if building > 0 {
        tracing::info!(building, "following the builds on GitHub again");
    }
    let state = otto::AppState {
        apps,
        releases,
        deployer,
        builds,
        settings,
    };
    let login = otto::web::LoginPages {
        sign_out_url: args.sign_out_url,
        login_admin_url: args.login_admin_url,
    };
    let app = otto::app(state, auth, login);

    let listener = tokio::net::TcpListener::bind(args.addr)
        .await
        .with_context(|| format!("binding {}", args.addr))?;
    tracing::info!(addr = %args.addr, version = env!("CARGO_PKG_VERSION"), "otto listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

#[cfg(debug_assertions)]
fn dev_mode(args: &Args) -> anyhow::Result<Option<otto::auth::Auth>> {
    Ok(args
        .dev
        .clone()
        .filter(|u| !u.trim().is_empty())
        .map(|user| {
            tracing::warn!(%user, "dev mode: no login, every request is this user");
            otto::auth::Auth::Dev(user)
        }))
}

/// Release builds have no dev mode. Say so rather than quietly ignore
/// OTTO_DEV, so nobody thinks a server is open when it isn't.
#[cfg(not(debug_assertions))]
fn dev_mode(_: &Args) -> anyhow::Result<Option<otto::auth::Auth>> {
    anyhow::ensure!(
        std::env::var_os("OTTO_DEV").is_none(),
        "OTTO_DEV is set, but this is a release build, which always needs login; unset it"
    );
    Ok(None)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
    tracing::info!("shutting down");
}
