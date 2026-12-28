import type { Planned } from '../publish/checks';
import { request } from '../api/request';
import type { LiveState } from './api';
import { withApproval } from './approvals';
import { t } from '../words';

export type DeployRun = {
  /** `outdated`: the host does not have the latest changes, and none are on their way. */
  state: 'running' | 'failed' | 'outdated' | 'success';
  kind: string;
  error?: string | null;
  at?: number | null;
  /** When the host gets the latest changes by itself. */
  dueAt?: number | null;
  progress?: { done: number; total: number } | null;
};

export type Status = {
  state: LiveState;
  error: string | null;
  finishedAt: number | null;
  /** Since when it fails, while the server tries again and again. */
  failedSince?: number | null;
  /** What visitors see meanwhile, and whether the server tries again by itself. */
  hint?: string | null;
  pages: number;
  deploy: DeployRun | null;
};

export type LivePage = {
  /** `null` while the page is not published. */
  path: string | null;
  url: string | null;
  /** What shows it: `url` once that address leads here, `path` until then. */
  open: string | null;
  home: boolean;
  /** Pages that could become the home page instead of this one. */
  pages: { id: string; title: string; slug: string }[];
  /** Title of the page at the front of the live site. */
  front: string | null;
  /** How many pages are live. */
  live: number;
  /** A date it is planned for. Taking it offline ends that. */
  plan?: Planned | null;
};

/** What visitors who open the site find there, after a page went offline. */
export function frontLine({ front, live }: Pick<LivePage, 'front' | 'live'>): string {
  if (front !== null) return t('pages.liveApi.your_home_page_is', { front });
  return live
    ? t('pages.liveApi.your_site_has_no_home')
    : t('pages.liveApi.no_page_is_live_now');
}

/** One language of a site with several. */
export type Tongue = {
  lang: string;
  /** What it calls itself. */
  name: string;
  /** In front of its addresses. Empty for the main one. */
  folder: string;
  rtl: boolean;
};

export type Site = {
  id: string;
  name: string;
  publicUrl: string | null;
  effectiveUrl: string | null;
  /** What opens the site: that address once it leads here, `/` until then. */
  openUrl: string;
  lang: string;
  /** All of them, the main one first. Absent with only one. */
  languages?: Tongue[];
  /** Whether the site has a `search.json`. */
  search: boolean;
  /** Whose clock visitors read. `null`: nobody has chosen, so it is UTC. */
  timeZone: string | null;
};

export const HOSTS: Record<string, string> = {
  cloudflare: t('pages.liveApi.cloudflare_pages'),
  workers: t('pages.liveApi.cloudflare_workers'),
  netlify: t('pages.liveApi.netlify'),
  s3: t('pages.liveApi.s3_or_r2'),
  webhook: t('pages.liveApi.the_deploy_webhook'),
};

async function call<T>(path: string, method = 'GET', body?: unknown, headers?: Record<string, string>): Promise<T> {
  try {
    return await request<T>(path, { method, body: body ?? (method === 'GET' ? undefined : {}), headers });
  } catch (cause) {
    // The browser's own words for a lost connection help nobody.
    throw cause instanceof TypeError ? new Error(t('pages.liveApi.connection_interrupted_try_again')) : cause;
  }
}

const id = encodeURIComponent;

export const readStatus = () => call<Status>('/publish/status');
export const rebuild = () => call<Status>('/publish/rebuild', 'POST');
export const livePage = (page: string) => call<LivePage>(`/pages/${id(page)}/live`);
export const makeHome = (page: string, headers?: Record<string, string>) =>
  call(`/pages/${id(page)}/home`, 'POST', undefined, headers);

export async function readSite(siteId?: string): Promise<Site> {
  const { sites } = await call<{ sites?: Site[] }>('/sites');
  const found = sites?.find(s => s.id === siteId) ?? sites?.[0];
  if (!found) throw new Error(t('pages.liveApi.create_a_page_first'));
  return found;
}

/** Every published page names the site and its address. `undefined` when the change needs an approval and got none. */
export const saveSite = async (siteId: string, change: { name?: string; publicUrl?: string; lang?: string; languages?: string[]; pagesChangeLanguage?: true; search?: boolean; timeZone?: string; midnightDates?: 'days' | 'moments' }) =>
  (await withApproval('manageSettings', null, (extra) => call<Site>('/sites/' + id(siteId), 'PATCH', change, extra)))?.value;

/** A question about an address nobody on the internet can open; empty when it looks right. */
export function addressDoubt(raw: string): string {
  let host = '';
  try {
    host = new URL(/^https?:\/\//i.test(raw.trim()) ? raw.trim() : 'https://' + raw.trim()).hostname;
  } catch {
    // The server says what is wrong with it.
  }
  // One name alone: no domain, and no IP address either.
  if (host === 'localhost' || !/^[a-z\d-]+$/.test(host)) return '';
  return t('pages.liveApi.has_no_ending_such_as', { host });
}

/** One line about a deploy that is running, missing or went wrong; empty when there is nothing to say. */
export function deployLine(run: DeployRun | null, now = Date.now()): string {
  if (!run) return '';
  if (run.dueAt && run.state !== 'running') {
    const seconds = Math.round((run.dueAt - now) / 1000);
    return seconds > 1 ? t('publish.bar.host', { seconds }) : t('publish.bar.hostNow');
  }
  const host = HOSTS[run.kind] ?? run.kind;
  if (run.state === 'failed') return t('pages.liveApi.sending_to_failed', { host, error: run.error ?? t('pages.liveApi.an_owner_can_see_why') });
  if (run.state === 'success') return '';
  if (run.state === 'outdated') return t('pages.liveApi.still_has_the_previous_version', { host: host[0]!.toUpperCase(), host2: host.slice(1) });
  const { done, total } = run.progress ?? { done: 0, total: 0 };
  return total ? t('pages.liveApi.sending_to_of_files', { host, done, total }) : t('pages.liveApi.sending_to', { host });
}
