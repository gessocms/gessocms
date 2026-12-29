import { request } from '../api/request';
import { History, type Rows, type VersionRow } from '../versions/History';
import { PagePreview } from '../canvas/PagePreview';
import { called } from '../look/called';
import type { Own } from '../look/names';
import { listPages, mainPage, tryLook } from '../look/shown';
import type { Node } from '../state/types';
import { Skeleton } from '../ui/kit';
import { useLoaded } from '../ui/loaded';
import type { Data } from './Appearance';
import { withApproval } from './approvals';
import './look-history.css';
import { t } from '../words';

const NAMES: Partial<Record<keyof Data, string>> = {
  theme: t('versions.history.look.parts.theme'),
  design: t('versions.history.look.parts.design'),
  header: t('versions.history.look.parts.header'),
  footer: t('versions.history.look.parts.footer'),
  around: t('versions.history.look.parts.around'),
  favicon: t('versions.history.look.parts.favicon'),
  webfont_url: t('versions.history.look.parts.webfont_url'),
};
const PARTS = Object.keys(NAMES) as (keyof Data)[];
/** An empty list and none at all look alike. */
const plain = (value: unknown) => JSON.stringify(Array.isArray(value) && !value.length ? null : value ?? null);

/** The parts of the look that are not alike, in words. */
export const partsThatDiffer = (a: Data, b: Data): string[] =>
  PARTS.filter((part) => plain(a[part]) !== plain(b[part])).map((part) => {
    const which = part === 'design' ? namesThatDiffer(a.design, b.design) : [];
    return which.length ? `${NAMES[part]} (${which.join(', ')})` : NAMES[part]!;
  });

/** Names and styles that one of two looks does not have, or has another value for. */
function namesThatDiffer(a: Own = {}, b: Own = {}): string[] {
  const all = (own: Own) => new Map((Object.keys(own) as (keyof Own)[]).flatMap((group) => (Array.isArray(own[group]) ? own[group] : []).map((one) => [`${group} ${one.id}`, one] as const)));
  const [was, now] = [all(a), all(b)];
  const ids = new Set([...was.keys(), ...now.keys()]);
  return [...ids].filter((id) => plain(was.get(id)) !== plain(now.get(id))).map((id) => called((now.get(id) ?? was.get(id))!.name));
}

type Shown = { id: string; root: Node };

/** A page of the site in a look, with the menu of today, or a small picture of the look when that does not work. */
function InLook({ siteId, look, links, page, title }: { siteId: string; look: Data; links: Data['links']; page: Shown | undefined | null; title: string }) {
  const { value, error } = useLoaded(async (signal) => {
    if (!page) return page;
    // Only owners decide about those two, and they show nothing.
    const { head_html: _, analytics: __, removed: ___, design, ...rest } = look as Data & { analytics?: unknown };
    return (await tryLook(siteId, { ...rest, links, own: design ?? {} }, page.id, signal)).canvas;
  }, [look, links, page?.id]);
  if (page === null || error) return <Sample look={look} links={links} />;
  if (!value || !page) return <Skeleton label={t('versions.history.loading')} lines={6} />;
  return <div class="look-shown"><PagePreview pageId={page.id} root={page.root} around={value} title={title} /></div>;
}

/** A small picture of a look: its colours and footer, around the menu of today, which stays. */
function Sample({ look, links }: { look: Data; links: Data['links'] }) {
  const { theme, footer } = look;
  const style = { color: theme?.ink, background: theme?.paper };
  return (
    <div class="look-sample" style={style}>
      <ul aria-label={t('versions.history.look.parts.links')}>
        {links.map(({ label, href, depth }) => <li key={label + href} class={depth ? 'is-under' : undefined}>{label}</li>)}
      </ul>
      <p class="look-type" aria-hidden="true"><b>{t('pages.LookHistory.aa')}</b> <span style={{ background: theme?.accent ?? theme?.ink }} /></p>
      {footer?.show && footer.text && <small>{footer.text}</small>}
    </div>
  );
}

/** Earlier headers, footers and colours, and the way to bring one back. The menu has no part in it. */
export function LookHistory({ siteId, now, restored, close }: {
  siteId: string;
  now: Data;
  restored: (look: Data) => void;
  close: () => void;
}) {
  const path = `/sites/${encodeURIComponent(siteId)}/appearance/versions`;
  const at = (row: VersionRow) => `${path}/${encodeURIComponent(row.id)}`;
  /** Null when there is no page to show a look with. */
  const page = useLoaded(async (signal): Promise<Shown | null> => {
    const id = mainPage(await listPages(signal));
    return id ? { id, root: (await request<{ root: Node }>('/pages/' + encodeURIComponent(id), { signal })).root } : null;
  }, []);
  const shown = page.error ? null : page.value;
  const inLook = (look: Data, title: string) => <InLook siteId={siteId} look={look} links={now.links} page={shown} title={title} />;
  return (
    <History<Data>
      live hint={t('versions.history.look.restoreLive')}
      title={t('versions.history.look.title')} empty={t('versions.history.look.empty')} now={now} close={close}
      rows={(signal) => request<Rows>(path, { signal })}
      read={(row, signal) => request<Data>(at(row), { signal })}
      view={(before, after) => {
        const parts = before ? partsThatDiffer(before, after) : [];
        return <>
          {before && <p>{parts.length ? t('versions.history.look.differs', { parts: parts.join(', ') }) : t('versions.history.nothing')}</p>}
          <div class="look-samples">
            {before && parts.length > 0 && <figure><figcaption>{t('versions.history.earlier')}</figcaption>{inLook(before, t('versions.history.earlier'))}</figure>}
            <figure>{before && parts.length > 0 && <figcaption>{t('versions.history.later')}</figcaption>}{inLook(after, t('versions.history.later'))}</figure>
          </div>
        </>;
      }}
      gist={(before, after) => partsThatDiffer(before, after).join(', ')}
      restore={{
        label: t('versions.history.look.restore'),
        async run(row) {
          const done = await withApproval('manageAppearance', { siteId, kind: 'appearance.restore', change: { version: row.id } }, (extra) =>
            request<Data>(at(row) + '/restore', { method: 'POST', headers: extra, body: { revision: now.revision } }));
          if (done) restored(done.value);
        },
      }}
    />
  );
}
