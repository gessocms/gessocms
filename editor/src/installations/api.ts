import { request } from '../api/request';

export interface Installation {
  id: string;
  name: string;
  /** The origin of its editor. */
  url: string;
  /** There is a key to ask it with. */
  asks: boolean;
  /** This person can sign in there from here. */
  signIn: boolean;
  /** For owners: who sees it, and whether signing in is on for them. */
  people?: string[];
  signInOn?: boolean;
}

export interface List {
  installations: Installation[];
  manages: boolean;
  team?: { id: string; name: string }[];
}

export interface State {
  /** Why nothing is known. */
  problem?: string;
  version?: string | null;
  /** The version here. */
  own?: string;
  publish?: string | null;
  publishedAt?: number | null;
  backupAt?: number | null;
  waiting?: number | null;
}

export interface Credentials { issuer: string; clientId: string; secret: string }

const at = (id: string) => `/installations/${encodeURIComponent(id)}`;

export const readList = (signal: AbortSignal) => request<List>('/installations', { signal });
export const addOne = (body: { name: string; url: string; key: string }) => request<{ id: string }>('/installations', { method: 'POST', body });
export const changeOne = (id: string, body: { name?: string; people?: string[]; key?: string }) => request<void>(at(id), { method: 'PATCH', body });
export const removeOne = (id: string) => request<void>(at(id), { method: 'DELETE' });
export const turnOn = (id: string) => request<Credentials>(`${at(id)}/sign-in`, { method: 'POST', body: {} });
export const turnOff = (id: string) => request<void>(`${at(id)}/sign-in`, { method: 'DELETE' });

/** Runs a few at a time, in the order they came. */
export function few(most: number) {
  let running = 0;
  const waiting: (() => void)[] = [];
  return async <T>(work: () => Promise<T>, signal: AbortSignal): Promise<T> => {
    if (running >= most) await new Promise<void>((go) => waiting.push(go));
    else running++;
    try {
      signal.throwIfAborted();
      return await work();
    } finally {
      const next = waiting.shift();
      if (next) next();
      else running--;
    }
  };
}

const inTurn = few(3);
export const readState = (id: string, signal: AbortSignal) => inTurn(() => request<State>(`${at(id)}/state`, { signal }), signal);

/** Where a person comes in. With one sign-in, the other side starts it by itself. */
export const wayIn = ({ url, signIn }: Pick<Installation, 'url' | 'signIn'>) => `${url}/editor/${signIn ? '?sso=go' : ''}`;
