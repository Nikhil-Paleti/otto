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
  name: string;
  repo: string;
  current: string | null;
  latest: Release | null;
  releases: Release[];
  checked_at: number | null;
  check_error: string | null;
  last_deploy: Deploy | null;
  /** The server can build this app itself. */
  can_build: boolean;
  /** When the server built what runs now; null when that's a release. */
  built_at: string | null;
}

/** Whether otto has a GitHub token, and the private apps it's for. */
export interface TokenStatus {
  set: boolean;
  apps: { name: string; repo: string }[];
}

export interface Config {
  sign_out_url: string | null;
}
