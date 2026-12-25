// Calls to otto's API. Errors come back as {"error": {"code", "message"}}.
import type { Adding, AppView, Config, Deploy, Line, NewApp, Settings } from './types';

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? {} : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
    credentials: 'same-origin',
  });
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    // A sign-in page or a proxy error: not JSON.
  }
  if (!res.ok) {
    const message =
      (data as { error?: { message?: string } } | null)?.error?.message ??
      `otto answered ${res.status}`;
    throw new ApiError(res.status, message);
  }
  return data as T;
}

export const api = {
  config: () => call<Config>('GET', '/api/config'),
  me: () => call<{ user: string }>('GET', '/api/me'),
  settings: () => call<Settings>('GET', '/api/settings'),
  /** Changes the settings given, and answers with all of them. */
  set: (change: Partial<Settings>) => call<Settings>('PATCH', '/api/settings', change),
  apps: () => call<AppView[]>('GET', '/api/apps'),
  adding: () => call<Adding>('GET', '/api/adding'),
  add: (app: NewApp) => call<AppView>('POST', '/api/apps', app),
  refresh: (app: string) => call<AppView>('POST', `/api/apps/${encodeURIComponent(app)}/refresh`),
  deploy: (app: string, release: string) =>
    call<{ id: number; kind: 'deploy' | 'rollback' }>(
      'POST',
      `/api/apps/${encodeURIComponent(app)}/deploy`,
      { release },
    ),
  build: (app: string) =>
    call<{ id: number; kind: 'build' }>('POST', `/api/apps/${encodeURIComponent(app)}/build`),
  save_token: (app: string, token: string) =>
    call<AppView>('PUT', `/api/apps/${encodeURIComponent(app)}/github-token`, { token }),
  remove_token: (app: string) =>
    call<AppView>('DELETE', `/api/apps/${encodeURIComponent(app)}/github-token`),
  build_token: () => call<{ saved: boolean }>('GET', '/api/build-token'),
  save_build_token: (token: string) => call<{ saved: boolean }>('PUT', '/api/build-token', { token }),
  remove_build_token: () => call<{ saved: boolean }>('DELETE', '/api/build-token'),
  /** Newest first; `before` is the id of the oldest one already here. */
  history: (limit = 30, { app, before }: { app?: string; before?: number } = {}) => {
    const q = new URLSearchParams({ limit: `${limit}` });
    if (app) q.set('app', app);
    if (before) q.set('before', `${before}`);
    return call<Deploy[]>('GET', `/api/deploys?${q}`);
  },
  deploy_log: (id: number, after: number) =>
    call<{ deploy: Deploy; lines: Line[] }>('GET', `/api/deploys/${id}?after=${after}`),
};
