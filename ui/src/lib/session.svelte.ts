// Who is signed in, what the server is, and the libraries they may use: loaded once at start and after sign-in.

import { api, type AuthState, type Library, type ServerInfo, type User } from './api';

export const session = $state<{
  ready: boolean;
  state: AuthState | null;
  user: User | null;
  info: ServerInfo | null;
  libraries: Library[];
  /** false when sign-in went over plain HTTP (the setup or login answer's `secure`). */
  secure: boolean;
  error: string | null;
}>({ ready: false, state: null, user: null, info: null, libraries: [], secure: true, error: null });

export const isAdmin = () => session.user?.role === 'owner' || session.user?.role === 'admin';
export const isOwner = () => session.user?.role === 'owner';

/** Libraries that are the person's own: their personal library, or one they own (the server's `scope=mine`). */
export function isMine(l: Library): boolean {
  const me = session.user?.id;
  return !!l.personal || (!!me && l.owner?.id === me);
}

/** Whether "Mine" and "Shared" can mean anything: some libraries are the person's, some are others'. */
export const hasMine = () => session.libraries.some(isMine);
export const hasShared = () => session.libraries.some((l) => !isMine(l) && !l.virtual);

export const writable = () => session.libraries.filter((l) => !l.readOnly && l.access !== 'read' && !l.offline);

export const libraryById = (id: string) => session.libraries.find((l) => l.id === id);

export const feature = (name: string) => !!session.info?.features?.[name];

export async function boot() {
  try {
    session.state = await api.state();
    session.user = session.state.user;
    if (session.user) await loadSignedIn();
  } catch (e) {
    session.error = (e as Error).message;
  }
  session.ready = true;
}

export async function loadSignedIn() {
  const [info, libraries] = await Promise.all([api.info(), api.libraries()]);
  session.info = info;
  session.libraries = libraries;
  if (info.user) session.user = info.user;
}

export async function refreshLibraries() {
  try {
    session.libraries = await api.libraries();
  } catch {
    /* keep what was shown */
  }
}

export function signedIn(user: User, secure: boolean) {
  session.user = user;
  session.secure = secure;
  if (session.state) {
    session.state.user = user;
    session.state.setup = false;
  }
}

export async function signOut() {
  try {
    await api.logout();
  } catch {
    /* gone already */
  }
  session.user = null;
  session.info = null;
  session.libraries = [];
  if (session.state) session.state.user = null;
}

/** The session ended on the server (401): back to sign-in. */
export function sessionLost() {
  if (!session.user) return;
  session.user = null;
  if (session.state) session.state.user = null;
}
