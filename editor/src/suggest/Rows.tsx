/** What a suggestion changes, in words, with what stands there now and what it would say: for the review and for the built-in AI. */
import type { ComponentChildren } from 'preact';
import type { Collection, Content, Names } from '../collections/model';
import { fieldsThatDiffer } from '../collections/words';
import type { Names as SiteNames } from '../look/names';
import type { Node } from '../state/types';
import { describeBlocks, type Detail } from '../versions/describe';
import { StyleValue } from '../versions/StyleValue';
import { shorten, textDiff } from '../versions/textDiff';
import { t } from '../words';
import { describeParts, movedFields, type Doc, type Sides } from './model';
import './rows.css';

const BLOCK: Record<string, string> = {
  added: t('pages.Changes.added'), removed: t('pages.Changes.removed'), edited: t('pages.Changes.changed'), moved: t('pages.Changes.moved'),
};
/** What the words of a block are called. Its title has them already. */
const WORDS = [t('versions.describe.text'), t('versions.describe.label')];

export interface Row extends Detail {
  /** What the block it is about is called. */
  block?: string;
  kind?: string;
  /** What the server calls the place: a block, a dot and a field, or the kind and the name of a value. */
  key?: string;
  /** What somebody made of it since. It stays like that. */
  now?: string;
  color?: boolean;
}

export function rowsOfPage(before: Node | undefined, after: Node, looks?: Record<string, string>): Row[] {
  return describeBlocks(before ?? { ...after, children: [] }, after, looks).flatMap(({ id, title, of, kind, details }): Row[] =>
    details.length
      ? details.map((detail) => (WORDS.includes(detail.what) ? { ...detail, what: '', block: of ?? title.split(' · ')[0], kind, key: id } : { ...detail, block: title, kind, key: id }))
      : [{ what: '', before: '', after: '', block: title, kind, key: id }]);
}

/** What is different about one page or entry of a suggestion. */
export function rowsOf(doc: Doc, both: Sides | undefined, collections: Collection[]): Row[] {
  const rows: Row[] = [];
  if (both && 'root' in both.after) {
    rows.push(...rowsOfPage((both.before as { root: Node } | null)?.root, both.after.root, both.looks));
  } else if (both) {
    const names: Names = { refs: new Map(both.refs.map((one) => [one.id, one])), media: new Map(both.media.map((one) => [one.id, one])) };
    const fields = collections.find(({ id }) => id === doc.collectionId)?.fields ?? [];
    const before = (both.before as Content | null) ?? { slug: '', data: {}, seo: {} };
    rows.push(...fieldsThatDiffer(fields, before, both.after as Content, names).map(([key, detail]) => ({ ...detail, key: '.' + key })));
  }
  // What is asked about stands beside the text of the other person already.
  const asked = movedFields(doc);
  return [...describeParts(doc.parts.filter((part) => !asked.includes(part))), ...rows];
}

/** One side of a text, with the words marked that go or come. */
function Text({ row, side, names }: { row: Row; side: 'before' | 'after'; names?: SiteNames }) {
  const value = row[side];
  if (row.css) return <StyleValue value={value} names={names} />;
  if (!value) return <em>{t('pages.Changes.nothing')}</em>;
  if (row.image && value.startsWith('/media/') && !value.endsWith('.file')) return <img src={value} alt="" loading="lazy" />;
  if (row.color) return <><span class="style-color" style={{ background: value }} aria-hidden="true" /> {value}</>;
  const mine = side === 'before' ? 'was' : 'now';
  return (
    <>
      {shorten(textDiff(row.before, row.after)).filter(({ kind }) => kind === 'same' || kind === mine).map(({ kind, text }, at) =>
        kind === 'same' ? text : side === 'before' ? <del key={at}>{text}</del> : <ins key={at}>{text}</ins>)}
    </>
  );
}

export function Beside({ left, right, row, names }: { left: string; right: string; row: Row; names?: SiteNames }) {
  return (
    <div class="beside-row">
      <div><small>{left}</small><p class="change-text"><Text row={row} side="before" names={names} /></p></div>
      <div><small>{right}</small><p class="change-text"><Text row={row} side="after" names={names} /></p></div>
    </div>
  );
}

const nameOf = ({ block, what }: Row) => [block, what].filter(Boolean).join(' · ');

/** `groups`: what is decided about together, by the place it is about. `action` stands beside the first row of each. */
export function Rows({ rows, names, groups = {}, sides = [t('suggest.now'), t('suggest.then')], action }: {
  rows: Row[]; names?: SiteNames; groups?: Record<string, string>; sides?: [string, string];
  action?: (group: string, name: string) => ComponentChildren;
}) {
  if (!rows.length) return null;
  const together = new Map<string, Row[]>();
  for (const row of rows) {
    const group = (row.key && groups[row.key]) ?? row.key ?? '';
    together.set(group, [...(together.get(group) ?? []), row]);
  }
  const known = new Set(Object.values(groups));
  return (
    <ol class="change-rows">
      {[...together].map(([group, some]) => (
        <li key={group}>
          <div>
            {some.map((row, at) => (
              <div key={at}>
                <h3>{row.kind && row.kind !== 'edited' && <span data-kind={row.kind}>{BLOCK[row.kind]}</span>} {nameOf(row)}</h3>
                {(row.before || row.after) && (row.before || row.css ? <Beside left={sides[0]} right={sides[1]} row={row} names={names} />
                  : <p class="change-text"><Text row={row} side="after" names={names} /></p>)}
                {row.now !== undefined && <p class="change-stays">{t('suggest.since.stays', { now: row.now || t('pages.Changes.nothing') })}</p>}
              </div>
            ))}
          </div>
          {action && known.has(group) && action(group, nameOf(some[0]!))}
        </li>
      ))}
    </ol>
  );
}
