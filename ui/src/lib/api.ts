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
  usage?: Usage;
  virtual?: boolean;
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
  /** With include=annotations (6.3). */
  annotations?: Annotations;
  /** With include=albums: how many albums this person sees hold it. */
  albums?: number;
  /** In an album's items: position, caption, who added it. */
  item?: { position: number; caption?: string | null; addedBy?: string | null; addedAt?: string | null };
}

export interface Annotations {
  rating: number;
  flag: number;
  label: string | null;
  title?: string | null;
  caption?: string | null;
  keywords: string[][];
  favourite: boolean;
  etag: string;
}

export interface AnnotationSet {
  rating?: number;
  flag?: number;
  label?: string | null;
  favourite?: boolean;
  keywords?: string[][] | { add?: string[][]; remove?: string[][] };
}

export type CollectionKind = 'album' | 'smart' | 'set';

export interface Collection {
  id: string;
  kind: CollectionKind;
  parent?: string | null;
  owner: { id: string; name: string };
  mine: boolean;
  access: 'edit' | 'view';
  /// Through a share: the caller's role.
  role?: ShareRole | null;
  name: string;
  description?: string | null;
  rules?: string | null;
  sort: string;
  cover?: { id: string; preview?: string | null; color?: string | null; focus?: unknown } | null;
  landing?: string | null;
  count: number;
  shared: boolean;
  created: string;
  updated: string;
  trashed?: string | null;
}

export interface Keyword {
  id: number;
  parent: number | null;
  name: string;
  count: number;
}

export interface Suggestion {
  type: 'album' | 'smart' | 'set' | 'folder' | 'keyword' | 'date';
  id?: string | number;
  name: string;
  library?: string;
  path?: string;
  count?: number;
  query: string;
}

export interface DupGroup {
  sha256: string;
  size: number;
  count: number;
  wasted: number;
  items: Entry[];
}

export type ShareRole = 'viewer' | 'contributor' | 'editor';
export type ShareAllow = 'originals' | 'zip' | 'dates' | 'captions';

export interface LinkOptions {
  title?: string | null;
  password?: string | null;
  expires?: string | null;
  allow?: ShareAllow[];
  maxPreview?: number;
  renew?: boolean;
}

export interface Share {
  id: string;
  target: string;
  createdBy: string;
  members: { user: string; role: ShareRole; display?: string | null; name?: string | null }[];
  link: { title?: string | null; password: boolean; expires?: string | null; allow: ShareAllow[]; maxPreview?: number | null } | null;
  created: string;
  usage: { views: number; downloads: number; uploads: number };
  /** Only when a link was just made or renewed: /s/<token>. */
  url?: string;
}

export interface Session {
  id: string;
  created: string;
  lastSeen: string;
  agent?: string | null;
  address?: string | null;
  current: boolean;
}

export interface SettingItem {
  key: string;
  value: unknown;
  default: unknown;
  source: 'default' | 'ui' | 'toml';
  applies: 'live' | 'restart' | 'file-only';
  kind: 'text' | 'bool' | 'int' | 'size' | 'list' | 'path' | 'choice';
  choices: string[];
  help: string;
  pending: boolean;
}

export interface Settings {
  items: SettingItem[];
  restartNeeded: boolean;
  restart: boolean;
}

export interface Usage {
  bytes: number;
  trashBytes?: number;
  files?: number;
  quota?: number | null;
}

export interface LibraryAccess {
  library: string;
  owner?: { id: string; name?: string } | null;
  visibility: 'everyone' | 'people' | 'private';
  everyoneAccess: 'read' | 'write';
  personal?: boolean;
  quota?: number | null;
  people: { id: string; name?: string; access: 'read' | 'write' }[];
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
  /** An upload-only key: the one folder it may upload into (it reads nothing). */
  uploadTo?: string | null;
}

export interface NewKey {
  name: string;
  /** Upload-only: the folder; the server makes the key read nothing and upload there only. */
  uploadTo?: string;
  scope?: 'read' | 'write';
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
  entry: (id: string, include?: string) => get<Entry>('/v1/entries/' + encodeURIComponent(id) + (include ? '?' + qs({ include }) : '')),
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

  // ---- organising (phase 4) ----
  collections: (p: { parent?: string; trashed?: boolean; kind?: string } = {}) =>
    get<{ items: Collection[] }>('/v1/collections?' + qs(p)),
  collection: (id: string) => get<Collection>('/v1/collections/' + encodeURIComponent(id)),
  createCollection: (b: { kind: CollectionKind; name: string; parent?: string; description?: string; rules?: string; sort?: string; items?: string[] }) =>
    post<Collection>('/v1/collections', b),
  updateCollection: (id: string, b: Record<string, unknown>) => patch<Collection>('/v1/collections/' + encodeURIComponent(id), b),
  trashCollection: (id: string) => del<null>('/v1/collections/' + encodeURIComponent(id)),
  items: (id: string, p: Record<string, string | number | boolean | undefined>, signal?: AbortSignal) =>
    get<Page<Entry>>('/v1/collections/' + encodeURIComponent(id) + '/items?' + qs(p), { signal }),
  addItems: (id: string, ids: string[], before?: string) =>
    post<{ added: number; already: number }>('/v1/collections/' + encodeURIComponent(id) + '/items', { ids, ...(before ? { before } : {}) }),
  moveItems: (id: string, ids: string[], before: string | null) =>
    patch<null>('/v1/collections/' + encodeURIComponent(id) + '/items', { ids, before }),
  captionItem: (id: string, item: string, caption: string | null) =>
    patch<null>('/v1/collections/' + encodeURIComponent(id) + '/items', { id: item, caption }),
  removeItems: (id: string, ids: string[]) =>
    call<{ removed: number }>('DELETE', '/v1/collections/' + encodeURIComponent(id) + '/items', { body: { ids } }),
  holding: (ids: string[]) =>
    post<{ items: { id: string; name: string; count: number; of: number; entries?: string[] }[] }>('/v1/collections/holding', { ids }),
  entryCollections: (id: string) => get<{ items: Collection[] }>('/v1/entries/' + encodeURIComponent(id) + '/collections'),
  annotate: (id: string, set: AnnotationSet) => patch<Annotations>('/v1/entries/' + encodeURIComponent(id) + '/annotations', set),
  annotateMany: (ids: string[], set: AnnotationSet) => post<{ updated: number }>('/v1/annotations', { ids, set }),
  keywords: () => get<{ items: Keyword[] }>('/v1/keywords'),
  updateKeyword: (id: number, b: { name?: string; parent?: number | null }) => patch<null>('/v1/keywords/' + id, b),
  search: (p: { q: string; cursor?: string; limit?: number; include?: string; sort?: string }, signal?: AbortSignal) =>
    get<Page<Entry> & { partial?: boolean }>('/v1/search?' + qs(p), { signal }),
  suggest: (q: string, signal?: AbortSignal) => get<{ items: Suggestion[] }>('/v1/search/suggest?' + qs({ q }), { signal }),
  duplicates: (p: { library?: string; cursor?: string; limit?: number }) =>
    get<{ groups: DupGroup[]; next?: string | null; total: { groups: number; wasted: number } }>('/v1/duplicates?' + qs(p)),
  keepDuplicate: (keep: string, trash: string[]) => post<{ kept: string; trashed: number }>('/v1/duplicates/keep', { keep, trash }),

  // ---- people (phase 3) ----
  meFull: () => get<{ user: User; libraries: string[]; usage: Usage; uploadTo: string | null }>('/auth/me'),
  updateMe: (b: { display?: string; accent?: string; uploadTo?: string | null; password?: string; current?: string }) =>
    patch<{ user: User }>('/auth/me', b),
  invite: (token: string) => get<{ name: string; display: string }>('/auth/invite/' + encodeURIComponent(token)),
  acceptInvite: (token: string, password: string) =>
    post<{ user: User; secure: boolean }>('/auth/invite/' + encodeURIComponent(token), { password }, { quiet401: true }),
  createUser: (b: { name: string; display?: string; role?: Role; password?: string; quota?: number }) =>
    post<{ user: User; invite: string | null }>('/v1/admin/users', b),
  updateUser: (id: string, b: { display?: string; role?: Role; quota?: number | null; disabled?: boolean }) =>
    patch<{ user: User; quota: number | null; disabled: boolean }>('/v1/admin/users/' + encodeURIComponent(id), b),
  removeUser: (id: string, handTo?: string) => del<null>('/v1/admin/users/' + encodeURIComponent(id) + (handTo ? '?' + qs({ handTo }) : '')),
  reinvite: (id: string) => post<{ invite: string }>('/v1/admin/users/' + encodeURIComponent(id) + '/invite'),
  access: (lib: string) => get<LibraryAccess>('/v1/libraries/' + encodeURIComponent(lib) + '/access'),
  putAccess: (lib: string, b: { visibility?: string; everyoneAccess?: string; people?: { id: string; access: string }[]; owner?: string }) =>
    call<LibraryAccess>('PUT', '/v1/libraries/' + encodeURIComponent(lib) + '/access', { body: b }),
  addLibrary: (b: { id: string; name: string; path: string; readOnly?: boolean; trashDays?: number; visibility?: string; owner?: string }) =>
    post<Library>('/v1/admin/libraries', b),
  updateLibrary: (id: string, b: { name?: string; trashDays?: number; readOnly?: boolean; quota?: number | null }) =>
    patch<Library>('/v1/admin/libraries/' + encodeURIComponent(id), b),
  detachLibrary: (id: string) => del<null>('/v1/admin/libraries/' + encodeURIComponent(id)),
  serverFolders: (path?: string) =>
    get<{ mounts?: { path: string; filesystem?: string; readOnly: boolean; free?: number; total?: number }[]; path?: string; folders?: { name: string; path: string }[]; free?: number; total?: number; readOnly?: boolean }>(
      '/v1/admin/folders' + (path ? '?' + qs({ path }) : ''),
    ),
  usage: () => get<{ libraries: { id: string; name: string; usage?: Usage | null }[]; people: { id: string; name: string; bytes: number; quota?: number | null }[] }>('/v1/admin/usage'),

  // ---- sharing and server settings (phase 5) ----
  shares: (target?: string) => get<{ items: Share[] }>('/v1/shares' + (target ? '?' + qs({ target }) : '')),
  createShare: (b: { target: string; members?: { user: string; role: ShareRole }[]; link?: LinkOptions }) => post<Share>('/v1/shares', b),
  updateShare: (id: string, b: { members?: { user: string; role: ShareRole }[]; link?: LinkOptions | null }) => patch<Share>('/v1/shares/' + encodeURIComponent(id), b),
  revokeShare: (id: string) => del<null>('/v1/shares/' + encodeURIComponent(id)),
  sharedWithMe: () => get<{ items: (Collection & { role: ShareRole; sharedBy: { id: string; name?: string } })[] }>('/v1/shared'),
  settings: () => get<Settings>('/v1/admin/settings'),
  setSettings: (b: Record<string, unknown>) => patch<Settings>('/v1/admin/settings', b),
  restart: () => post<null>('/v1/admin/restart'),
  pause: () => post<{ paused: boolean }>('/v1/admin/pause'),
  resume: () => post<{ paused: boolean }>('/v1/admin/resume'),
  tls: () => get<{ enabled: boolean; subject?: string; issuer?: string; notBefore?: string; notAfter?: string; reloadable?: boolean }>('/v1/admin/tls'),
  putTls: (cert: string, key: string) => call<{ subject?: string; notAfter?: string }>('PUT', '/v1/admin/tls', { body: { cert, key } }),

  // ---- sessions, people, storage, backups ----
  sessions: () => get<{ items: Session[] }>('/auth/sessions'),
  endSession: (id: string) => del<null>('/auth/sessions/' + encodeURIComponent(id)),
  endOtherSessions: () => post<{ ended: number }>('/auth/sessions/end-others'),
  userSessions: (user: string) => get<{ items: Session[] }>('/v1/admin/users/' + encodeURIComponent(user) + '/sessions'),
  endUserSessions: (user: string) => del<{ ended: number }>('/v1/admin/users/' + encodeURIComponent(user) + '/sessions'),
  people: () => get<{ items: { id: string; name: string; display: string }[] }>('/v1/people'),
  libraryStorage: (id: string) =>
    get<{ byKind: { kind: string; files: number; bytes: number }[]; byYear: { year: string; files: number; bytes: number }[]; largestFolders: { id: string; path: string; files: number; bytes: number }[]; trash: { files: number; bytes: number } }>(
      '/v1/admin/libraries/' + encodeURIComponent(id) + '/storage',
    ),
  rescan: (id: string) => post<null>('/v1/admin/libraries/' + encodeURIComponent(id) + '/rescan'),
  backups: () => get<{ items: { name: string; size: number; created: string }[]; keep?: number }>('/v1/admin/backups'),
  makeBackup: () => post<{ name: string; size?: number; created?: string }>('/v1/admin/backups'),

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
