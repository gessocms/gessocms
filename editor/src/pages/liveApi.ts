import { isRecord } from '../state/guards';
import { headers, type LiveState } from './api';

export type DeployRun = {
  /** `outdated`: the host does not have the latest changes, and none are on their way. */
  state: 'running' | 'failed' | 'outdated' | 'success';
  kind: string;
  error?: string | null;
  at?: number | null;
  progress?: { done: number; total: number } | null;
};

export type Status = {
  state: LiveState;
  error: string | null;
  finishedAt: number | null;
  pages: number;
  deploy: DeployRun | null;
};

export type LivePage = {
  /** `null` while the page is not published. */
  path: string | null;
  url: string | null;
  home: boolean;
  /** Pages that could become the home page instead of this one. */
  pages: { id: string; title: string }[];
};

export type Site = {
  id: string;
  name: string;
  publicUrl: string | null;
  effectiveUrl: string | null;
  lang: string;
};

export const HOSTS: Record<string, string> = {
  cloudflare: 'Cloudflare Pages',
  netlify: 'Netlify',
  s3: 'S3 or R2',
  webhook: 'the deploy webhook',
};

async function call(path: string, method = 'GET', body?: unknown): Promise<Record<string, unknown>> {
  const init: RequestInit = method === 'GET'
    ? {}
    : { method, headers: headers(document.cookie), body: JSON.stringify(body ?? {}) };
  let res: Response;
  try {
    res = await fetch('/api/editor' + path, init);
  } catch {
    throw new Error('Connection interrupted. Try again.');
  }
  const data: unknown = await res.json().catch(() => null);
  if (!res.ok) {
    const said = isRecord(data) ? data.message : null;
    throw new Error(typeof said === 'string' && said ? said : `The server answered ${res.status}.`);
  }
  if (!isRecord(data)) throw new Error('Unexpected response from the server.');
  return data;
}

const id = encodeURIComponent;

export const readStatus = () => call('/publish/status') as Promise<unknown> as Promise<Status>;
export const rebuild = () => call('/publish/rebuild', 'POST') as Promise<unknown> as Promise<Status>;
export const livePage = (page: string) => call(`/pages/${id(page)}/live`) as Promise<unknown> as Promise<LivePage>;
export const makeHome = (page: string) => call(`/pages/${id(page)}/home`, 'POST');

export async function readSite(siteId?: string): Promise<Site> {
  const { sites } = await call('/sites');
  const found = Array.isArray(sites) && (sites.find(s => s.id === siteId) ?? sites[0]);
  if (!found) throw new Error('Create a page first.');
  return found as Site;
}

export const saveSite = (siteId: string, change: { name?: string; publicUrl?: string; lang?: string }) =>
  call('/sites/' + id(siteId), 'PATCH', change) as Promise<unknown> as Promise<Site>;

/** One line about a deploy that is running, missing or went wrong; empty when there is nothing to say. */
export function deployLine(run: DeployRun | null): string {
  if (!run) return '';
  const host = HOSTS[run.kind] ?? run.kind;
  if (run.state === 'failed') return `Sending to ${host} failed. ${run.error ?? 'An owner can see why in Settings.'}`;
  if (run.state === 'success') return '';
  if (run.state === 'outdated') return `${host[0]!.toUpperCase()}${host.slice(1)} still has the previous version. An owner can deploy it under Settings.`;
  const { done, total } = run.progress ?? { done: 0, total: 0 };
  return total ? `Sending to ${host}: ${done} of ${total} files` : `Sending to ${host}…`;
}
