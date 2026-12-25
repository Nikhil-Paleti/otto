// What otto's API sends (src/api.rs, src/deploy.rs, src/releases.rs).

export interface Release {
  tag: string;
  title: string;
  published_at: string | null;
  url: string;
  /** A static site's files, not a program. */
  site: boolean;
}

/** Main's newest commit, for a site the server builds. */
export interface Main {
  /** What a build of it is called. */
  tag: string;
  title: string;
  committed_at: string | null;
  /**
   * Where what runs is on main: the newest commit, one of the 100 newest, or
   * not among those. Null while otto doesn't know what runs.
   */
  running: 'newest' | 'older' | 'unknown' | null;
}

/** `building`: GitHub builds it, and nothing has changed on the server yet. */
export type DeployStatus =
  | 'building'
  | 'running'
  | 'ok'
  | 'rolled_back'
  | 'broken'
  | 'refused'
  | 'build_failed'
  | 'failed'
  | 'interrupted';

/** `build`: the server built main's newest commit itself, then deployed it. */
export type DeployKind = 'deploy' | 'rollback' | 'build';

export interface Deploy {
  id: number;
  app: string;
  release: string;
  previous: string | null;
  kind: DeployKind;
  by_user: string;
  started_at: number;
  finished_at: number | null;
  status: DeployStatus;
  exit_code: number | null;
  /** The page of the run on GitHub that built it, if otto started one. */
  build_url: string | null;
}

export interface Line {
  seq: number;
  at: number;
  text: string;
}

export interface AppView {
  /** Its name in addresses and otto's API. */
  name: string;
  /** What the pages call it. */
  shown_name: string;
  repo: string;
  current: string | null;
  latest: Release | null;
  releases: Release[];
  checked_at: number | null;
  check_error: string | null;
  last_deploy: Deploy | null;
  /** Its repository is private, so otto reads it with a token of its own. */
  private: boolean;
  /** Whether otto has that token. */
  token_saved: boolean;
  /** The server can build this app itself. */
  can_build: boolean;
  /** Whether otto can have GitHub build this app; null when it has no Release workflow. */
  github_build: 'ready' | 'needs_token' | null;
  /** Null for an app the server doesn't build, and until otto has read it. */
  main: Main | null;
  /** What it was added as on otto's page; null for one set up by hand. */
  added: 'site' | 'app' | null;
  /** When the server built what runs now; null when that's a release. */
  built_at: string | null;
}

/** Whose GitHub repositories can be added, or why nothing can be yet (src/adding.rs). */
export interface Adding {
  owner: string | null;
  problem: string | null;
}

export interface NewApp {
  kind: 'site' | 'app';
  name: string;
  /** Its name on GitHub, without the owner. */
  repository: string;
  /** A website's address, or the port an app answers on. */
  at: string;
  private: boolean;
}

export interface Config {
  sign_out_url: string | null;
  /** Where he chooses which AI apps can sign in. */
  login_admin_url: string | null;
}

/** What he sets in Settings (src/settings.rs). */
export interface Settings {
  check_minutes: number;
  deploy_wait_minutes: number;
  builds_listed: number;
  ask_before_deploy: boolean;
  theme_color: string;
}
