import { isRecord } from '../state/guards';
import { t } from '../words';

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
  /** Host of the description of an app. */
  source: string;
  /** What was agreed to, and what it may do now. */
  level: Level;
  may: Level;
  mine: boolean;
  /** The role needs two-step sign-in now, and this was connected without it. */
  stopped: boolean;
  person: string;
  createdAt: number;
  lastUsedAt: number | null;
  endsAt: number | null;
}

export interface Limits {
  perMinute: number;
  perDay: number;
  /** Edits in one call. */
  edits: number;
  kilobytes: number;
}

export interface Overview {
  address: string;
  levels: Offered[];
  /** The person's own first, all of them. */
  connections: Connection[];
  /** Where the connections of other people go on. */
  next: string | null;
  /** Only for people who may change them. */
  limits: Limits | null;
  /** Set in the demo: what is switched off here, as a sentence. */
  demo?: string;
}

interface App {
  app: string;
  from: string;
  returnTo: string;
  local: boolean;
}

export interface Asked extends App {
  site: string;
  person: string;
  levels: Offered[];
  /** What the person has with this app already. */
  same: { count: number; createdAt: number; lastUsedAt: number | null } | null;
  full: boolean;
}

/** A request that cannot be answered. The person decides whether to go back. */
export interface Faulty extends App {
  problem: string;
  back: string;
}

export const isFaulty = (reply: Asked | Faulty): reply is Faulty => 'problem' in reply;

/** An app on the web has one place for its connection. One on a computer can run on several. */
export const replaces = (asked: Asked): boolean => !!asked.same && !asked.local;

export const hasRoom = (asked: Asked, replace: boolean): boolean => !asked.full || (replace && !!asked.same);

/** Adds a part of the list, without what is there already. */
export const joined = (list: Connection[], more: Connection[]): Connection[] =>
  [...list, ...more.filter(({ id }) => !list.some((one) => one.id === id))];

/** Tells those apart that have one name: "1 of 2" for each, by its id. */
export function twins<T extends { id: string }>(list: T[], name: (one: T) => string): Map<string, string> {
  const same = new Map<string, T[]>();
  for (const one of list) same.set(name(one), [...same.get(name(one)) ?? [], one]);
  return new Map([...same.values()].filter((group) => group.length > 1)
    .flatMap((group) => group.map(({ id }, at) => [id, t('connect.logic.of', { value: at + 1, count: group.length })] as const)));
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
  return isRecord(reply) ? webAddress(reply.redirect) : '';
}

export const webAddress = (to: unknown): string => typeof to === 'string' && /^https?:\/\//.test(to) ? to : '';

/** Single quotes keep a shell from reading anything in the address. */
export const command = (address: string): string => t('connect.logic.claude_mcp_add_transport_http', { address });
