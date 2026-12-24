import { request } from '../api/request';
import { History, type VersionRow } from '../versions/History';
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
  PARTS.filter((part) => plain(a[part]) !== plain(b[part])).map((part) => NAMES[part]!);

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
  return (
    <History<Data>
      title={t('versions.history.look.title')} empty={t('versions.history.look.empty')} now={now} close={close}
      rows={(signal) => request<{ versions: VersionRow[] }>(path, { signal }).then((found) => found.versions)}
      read={(row, signal) => request<Data>(at(row), { signal })}
      view={(before, after) => {
        const parts = before ? partsThatDiffer(before, after) : [];
        return <>
          {before && <p>{parts.length ? t('versions.history.look.differs', { parts: parts.join(', ') }) : t('versions.history.nothing')}</p>}
          <div class="look-samples">
            {before && parts.length > 0 && <figure><figcaption>{t('versions.history.earlier')}</figcaption><Sample look={before} links={now.links} /></figure>}
            <figure>{before && parts.length > 0 && <figcaption>{t('versions.history.later')}</figcaption>}<Sample look={after} links={now.links} /></figure>
          </div>
        </>;
      }}
      restore={{
        label: t('versions.history.look.restore'),
        async run(row) {
          const done = await withApproval('manageAppearance', null, (extra) =>
            request<Data>(at(row) + '/restore', { method: 'POST', headers: extra, body: { revision: now.revision } }));
          if (done) restored(done.value);
        },
      }}
    />
  );
}
