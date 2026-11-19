// The API, as the UI uses it (docs/api.md; the session endpoints in docs/proposal.md 6). Same origin, the session
// cookie, and `X-Wirephoto: 1` on every request that changes something (the server refuses session writes without it).

export type Role = 'owner' | 'admin' | 'member';

export interface User {
  id: string;
  name: string;
  display: string;
  role: Role;
  accent?: string;
  personal?: string | null;
}

export interface AuthState {
  name: string;
  version: string;
  ui: boolean;
  setup: boolean;
  user: User | null;
}

export interface Library {
  id: string;
  name: string;
  root: string;
  readOnly: boolean;
  trashDays: number;
  indexing?: { state: string; done: number; total: number };
  watch: string;
  offline?: string;
  owner?: { id: string; name: string };
  visibility?: 'everyone' | 'people' | 'private' | string;
  access?: 'read' | 'write';
  personal?: boolean;
}

export interface AdminLibrary extends Library {
  path: string;
  browsable: boolean;
  everyoneAccess: string;
  people: { id: string; name?: string; access: string }[];
}

export type Kind = 'folder' | 'image' | 'raw' | 'video' | 'other';

export interface Media {
  width?: number;
  height?: number;
  orientation?: number;
  taken?: string;
  duration?: number;
  color?: string;
}

export interface Entry {
  id: string;
  library: string;
  parent?: string;
  kind: Kind;
  name: string;
  path: string;
  mime?: string;
  size?: number;
  modified: string;
  etag: string;
  sha256?: string;
  media?: Media;
  trashed?: boolean;
  urls?: { content?: string; preview?: string };
  counts?: { folders: number; files: number };
}

export interface Page<T> {
  items: T[];
  next?: string;
}

export interface ServerInfo {
  name: string;
  version: string;
  previews: { sizes: number[] };
  limits: { pageSize: number; batch: number; previews: number };
  uploads?: { tus?: string };
  features?: Record<string, boolean>;
  user?: User;
}

export interface Key {
  id: string;
  name: string;
  scope: 'read' | 'write';
  scopes: string[];
  libraries?: string[];
  origin?: string;
  owner?: string;
  ownerName?: string;
  created: number;
  expires?: number;
  lastUsed?: number;
  disabled: boolean;
  albumFolders: boolean;
}

export interface NewKey {
  name: string;
  scope: 'read' | 'write';
  scopes?: string[];
  libraries?: string[];
  origin?: string;
  expires?: number;
  albumFolders?: boolean;
}

export interface AuditRow {
  time: number;
  op: string;
  key?: string | null;
  user?: string | null;
  client?: string | null;
  path?: string | null;
  detail: string;
  status: number;
  ms: number;
}

export interface AdminUser {
  id: string;
  name: string;
  display: string;
  role: Role;
  personal?: string | null;
  quota?: number | null;
  created: number;
  disabled: boolean;
  invited: boolean;
}

export interface TimelineBucket {
  day: string;
  count: number;
  aspect: number;
}

export interface Timeline {
  buckets: TimelineBucket[];
  undated: number;
  unread: number;
}

export interface UploadTarget {
  folder: string;
  library: string;
  path: string;
}

/** An error the server described (problem+json); `message` is its `detail`, for people. */
export class ApiError extends Error {
  status: number;
  code?: string;
  title?: string;
  constructor(status: number, message: string, code?: string, title?: string) {
    super(message);
    this.status = status;
    this.code = code;
    this.title = title;
  }
}

/** Called when a request answers 401: the session is gone (signed out elsewhere, expired). */
let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(fn: () => void) {
  onUnauthorized = fn;
}

async function readError(res: Response): Promise<ApiError> {
  let body: { detail?: string; title?: string; code?: string } | null = null;
  try {
    body = await res.json();
  } catch {
    /* not JSON */
  }
  const msg = body?.detail || body?.title || `The server answered ${res.status} ${res.statusText}`.trim();
  return new ApiError(res.status, msg, body?.code, body?.title);
}

export interface CallOpts {
  body?: unknown;
  headers?: Record<string, string>;
  signal?: AbortSignal;
  /** Do not treat a 401 as the end of the session (the sign-in call itself). */
  quiet401?: boolean;
}

export async function call<T>(method: string, path: string, opts: CallOpts = {}): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json', ...(opts.headers || {}) };
  if (method !== 'GET' && method !== 'HEAD') headers['X-Wirephoto'] = '1';
  let body: BodyInit | undefined;
  if (opts.body !== undefined) {
    headers['Content-Type'] = 'application/json';
    body = JSON.stringify(opts.body);
  }
  let res: Response;
  try {
    res = await fetch(path, { method, headers, body, credentials: 'same-origin', cache: 'no-store', signal: opts.signal });
  } catch (e) {
    if ((e as Error).name === 'AbortError') throw e;
    throw new ApiError(0, 'The server cannot be reached. Is it running?');
  }
  if (!res.ok) {
    if (res.status === 401 && !opts.quiet401 && onUnauthorized) onUnauthorized();
    throw await readError(res);
  }
  if (res.status === 204 || res.headers.get('Content-Length') === '0') return null as T;
  const text = await res.text();
  return (text ? JSON.parse(text) : null) as T;
}

export const get = <T>(path: string, opts?: CallOpts) => call<T>('GET', path, opts);
export const post = <T>(path: string, body?: unknown, opts?: CallOpts) => call<T>('POST', path, { ...opts, body });
export const patch = <T>(path: string, body?: unknown, opts?: CallOpts) => call<T>('PATCH', path, { ...opts, body });
export const del = <T>(path: string, opts?: CallOpts) => call<T>('DELETE', path, opts);

/** A query string from the defined values: `qs({a: 1, b: undefined})` is `a=1`. */
export function qs(params: Record<string, string | number | boolean | undefined | null>): string {
  return Object.entries(params)
    .filter(([, v]) => v !== undefined && v !== null && v !== '')
    .map(([k, v]) => encodeURIComponent(k) + '=' + encodeURIComponent(String(v)))
    .join('&');
}

/** A 404 answer: an endpoint this server does not have yet (the UI falls back), or a missing thing. */
export const isMissing = (e: unknown) => e instanceof ApiError && e.status === 404;

// ---- the calls -----------------------------------------------------------------------------------------------

export const api = {
  state: () => get<AuthState>('/auth/state'),
  setup: (b: { code: string; name: string; display?: string; password: string }) =>
    post<{ user: User; secure: boolean }>('/auth/setup', b, { quiet401: true }),
  login: (b: { name: string; password: string }) =>
    post<{ user: User; secure: boolean }>('/auth/login', b, { quiet401: true }),
  logout: () => post<null>('/auth/logout'),
  me: () => get<{ user: User; libraries: string[] }>('/auth/me'),
  info: () => get<ServerInfo>('/v1'),
  libraries: () => get<Library[]>('/v1/libraries'),
  entry: (id: string) => get<Entry>('/v1/entries/' + encodeURIComponent(id)),
  entries: (params: Record<string, string | number | boolean | undefined>, signal?: AbortSignal) =>
    get<Page<Entry>>('/v1/entries?' + qs(params), { signal }),
  async entriesAll(params: Record<string, string | number | boolean | undefined>): Promise<Entry[]> {
    let items: Entry[] = [];
    let cursor: string | undefined;
    do {
      const page = await api.entries({ ...params, limit: 1000, cursor });
      items = items.concat(page.items || []);
      cursor = page.next;
    } while (cursor);
    return items;
  },
  createFolder: (parent: string, name: string) => post<Entry>('/v1/entries', { parent, name, kind: 'folder' }),
  copy: (parent: string, copyOf: string) => post<Entry>('/v1/entries', { parent, copyOf }),
  rename: (id: string, name: string) => patch<Entry>('/v1/entries/' + encodeURIComponent(id), { name }),
  move: (id: string, parent: string) => patch<Entry>('/v1/entries/' + encodeURIComponent(id), { parent }),
  trash: (id: string) => del<null>('/v1/entries/' + encodeURIComponent(id)),
  restore: (id: string) => patch<Entry>('/v1/entries/' + encodeURIComponent(id), { trashed: false }),
  batch: (requests: { method: string; path: string; body?: unknown }[]) =>
    post<{ responses: { status: number; body: any }[] }>('/v1/batch', { requests }),
  timeline: (scope: string, signal?: AbortSignal) => get<Timeline>('/v1/timeline?' + qs({ scope }), { signal }),
  uploadTarget: (b: { folder?: string; collection?: string }) => post<UploadTarget>('/v1/uploads/target', b),

  status: () => get<any>('/v1/admin/status'),
  keys: (admin: boolean) => get<{ items: Key[] }>(admin ? '/v1/admin/keys' : '/v1/keys'),
  createKey: (admin: boolean, k: NewKey) => post<{ key: Key; token: string }>(admin ? '/v1/admin/keys' : '/v1/keys', k),
  revokeKey: (admin: boolean, id: string) =>
    del<null>((admin ? '/v1/admin/keys/' : '/v1/keys/') + encodeURIComponent(id)),
  audit: (p: { since?: number; who?: string; op?: string; limit?: number }) =>
    get<{ items: AuditRow[] }>('/v1/admin/audit?' + qs(p)),
  adminLibraries: () => get<{ items: AdminLibrary[] }>('/v1/admin/libraries'),
  users: () => get<{ items: AdminUser[] }>('/v1/admin/users'),
};

/** A preview URL at `size` from the entry's template, or null. */
export function previewUrl(e: Entry, size: number): string | null {
  const t = e.urls?.preview;
  return t ? t.replace('{size}', String(size)) : null;
}
