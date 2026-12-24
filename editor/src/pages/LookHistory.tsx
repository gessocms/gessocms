import { request } from '../api/request';
import { History, type VersionRow } from '../versions/History';
import { history as words } from '../words/history';
import type { Data } from './Appearance';
import { withApproval } from './approvals';
import './look-history.css';

const PARTS = Object.keys(words.look.parts) as (keyof Data)[];
/** An empty list and none at all look alike. */
const plain = (value: unknown) => JSON.stringify(Array.isArray(value) && !value.length ? null : value ?? null);

/** The parts of the look that are not alike, in words. */
export const partsThatDiffer = (a: Data, b: Data): string[] =>
  PARTS.filter((part) => plain(a[part]) !== plain(b[part])).map((part) => words.look.parts[part]!);

/** A small picture of a look: its colours, menu and footer. */
function Sample({ look }: { look: Data }) {
  const { theme, links, footer } = look;
  const style = { color: theme?.ink, background: theme?.paper };
  return (
    <div class="look-sample" style={style}>
      <ul aria-label={words.look.parts.links}>
        {links.map(({ label, href, depth }) => <li key={label + href} class={depth ? 'is-under' : undefined}>{label}</li>)}
      </ul>
      <p aria-hidden="true"><b>Aa</b> <span style={{ background: theme?.accent ?? theme?.ink }} /></p>
      {footer?.show && footer.text && <small>{footer.text}</small>}
    </div>
  );
}

/** Earlier menus, headers and colours, and the way to bring one back. */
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
      title={words.look.title} empty={words.look.empty} now={now} close={close}
      rows={(signal) => request<{ versions: VersionRow[] }>(path, { signal }).then((found) => found.versions)}
      read={(row, signal) => request<Data>(at(row), { signal })}
      view={(before, after) => {
        const parts = before ? partsThatDiffer(before, after) : [];
        return <>
          {before && <p>{parts.length ? words.look.differs(parts.join(', ')) : words.nothing}</p>}
          <div class="look-samples">
            {before && parts.length > 0 && <figure><figcaption>{words.earlier}</figcaption><Sample look={before} /></figure>}
            <figure>{before && parts.length > 0 && <figcaption>{words.later}</figcaption>}<Sample look={after} /></figure>
          </div>
        </>;
      }}
      restore={{
        label: words.look.restore,
        async run(row) {
          const done = await withApproval('manageAppearance', null, (extra) =>
            request<Data>(at(row) + '/restore', { method: 'POST', headers: extra, body: { revision: now.revision } }));
          if (done) restored(done.value);
        },
      }}
    />
  );
}
