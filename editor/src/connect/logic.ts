import { isRecord } from '../state/guards';

export type Level = 'look' | 'suggest' | 'publish';
export type Reach = 'ok' | 'computer' | 'network' | 'notHttps' | 'dns' | 'tls' | 'silent' | 'other';

/** A level that exists on this server. `tools` is what it adds to the one before. */
export interface Offered {
  level: Level;
  allowed: boolean;
  tools: string[];
}

export interface Connection {
  id: string;
  kind: 'app' | 'key';
  name: string;
  host: string;
  /** What was agreed to, and what it may do now. */
  level: Level;
  may: Level;
  mine: boolean;
  person: string;
  createdAt: number;
  lastUsedAt: number | null;
  endsAt: number | null;
}

export interface Limits {
  perMinute: number;
  perDay: number;
  kilobytes: number;
}

export interface Overview {
  address: string;
  levels: Offered[];
  connections: Connection[];
  /** Only for people who may change them. */
  limits: Limits | null;
}

export interface Asked {
  app: string;
  from: string;
  returnTo: string;
  local: boolean;
  site: string;
  person: string;
  levels: Offered[];
}

/** "Suggest changes" where that exists and the person may give it, otherwise "Look". */
export function preselected(levels: Offered[]): Level {
  return levels.some((one) => one.level === 'suggest' && one.allowed) ? 'suggest' : 'look';
}

/** The most an app can do on this server, for the sentence at the top. */
export const most = (levels: Offered[]): Level => levels.at(-1)?.level ?? 'look';

/** Everything a level can do: its own tools and those of the levels before. */
export function toolsUpTo(levels: Offered[], level: Level): string[] {
  const end = levels.findIndex((one) => one.level === level);
  return levels.slice(0, end + 1).flatMap((one) => one.tools);
}

/** What the app put into its link, as the server handed it on. */
export const askedFor = (search: string): string => new URLSearchParams(search).get('connect') ?? '';

/**
 * The address to go back to. The server has checked it; this only keeps a
 * reply that is not one from running as a script.
 */
export function wayBack(reply: unknown): string {
  const to = isRecord(reply) && typeof reply.redirect === 'string' ? reply.redirect : '';
  return /^https?:\/\//.test(to) ? to : '';
}

/** Single quotes keep a shell from reading anything in the address. */
export const command = (address: string): string => `claude mcp add --transport http gesso '${address}'`;
