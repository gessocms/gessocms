import { request } from '../api/request';
import type { LiveState } from './api';
import { withApproval } from './approvals';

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

async function call<T>(path: string, method = 'GET', body?: unknown, headers?: Record<string, string>): Promise<T> {
  try {
    return await request<T>(path, { method, body: body ?? (method === 'GET' ? undefined : {}), headers });
  } catch (cause) {
    // The browser's own words for a lost connection help nobody.
    throw cause instanceof TypeError ? new Error('Connection interrupted. Try again.') : cause;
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
  if (!found) throw new Error('Create a page first.');
  return found;
}

/** Every published page names the site and its address. `undefined` when the change needs an approval and got none. */
export const saveSite = async (siteId: string, change: { name?: string; publicUrl?: string; lang?: string }) =>
  (await withApproval('manageSettings', null, (extra) => call<Site>('/sites/' + id(siteId), 'PATCH', change, extra)))?.value;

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
