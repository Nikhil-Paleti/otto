// What otto's API sends (src/api.rs, src/deploy.rs, src/releases.rs).

export interface Release {
  tag: string;
  title: string;
  published_at: string | null;
  url: string;
  /** A static site's files, not a program. */
  site: boolean;
}

export type DeployStatus =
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
  /** What it was added as on otto's page; null for one set up by hand. */
  added: 'site' | 'app' | null;
  /** When the server built what runs now; null when that's a release. */
  built_at: string | null;
}

export interface Config {
  sign_out_url: string | null;
}

/** What he sets in Settings (src/settings.rs). */
export interface Settings {
  check_minutes: number;
  deploy_wait_minutes: number;
  builds_listed: number;
  ask_before_deploy: boolean;
  theme_color: string;
}
