import { useEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { firstWords } from '../layers/acts';
import { host } from '../panels/design/host';
import type { Node, NodeId, SectionTexts } from '../state/types';
import { useLoaded } from '../ui/loaded';
import { sectionOp, SECTIONS } from './catalogue';
import './chooser.css';
import { t } from '../words';

/** What this site puts into a section by itself, and the sections it has nothing for yet. */
interface Own {
  texts: Record<string, SectionTexts>;
  missing: string[];
}

const ALL = SECTIONS.map((section) => ({ ...section, find: `${section.name} ${section.about} ${section.search}`.toLowerCase() }));

/** The ready-made sections in the look of the site. Loaded on demand as `assets/sections.js`. */
export function Chooser({ root, selection, above, site, onAdded, close }: {
  root: Node; selection: NodeId | null; /** Before the selected section, not after it. */ above?: boolean; site: string; onAdded?: (id: NodeId) => void; close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [query, search] = useState('');
  const [refused, refuse] = useState(false);
  const base = `/sites/${encodeURIComponent(site)}/sections`;
  // Without the answer a section can still be added. Its list or its form is chosen afterwards.
  const own = useLoaded<Own>((signal) => request(base, { signal }), [site]).value;
  useEffect(() => dialog.current?.showModal(), []);
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = ALL.filter((section) => words.every((word) => section.find.includes(word)));
  const add = (id: string) => {
    const op = sectionOp(root, selection, id, own?.texts[id]);
    if (!op) return refuse(true);
    if (above) op.index = Math.max(op.index! - 1, 0);
    const { store } = host();
    const first = ((onAdded && firstWords(op.node)) || op.node).id;
    // Nothing behind a dialog that is still open can take the focus.
    dialog.current?.close();
    onAdded?.(first);
    store.apply([op]);
    store.select(first);
  };
  return (
    <dialog ref={dialog} class="section-chooser" aria-labelledby="section-chooser-title" onClose={close}>
      <header>
        <h2 id="section-chooser-title">{t('sections.Chooser.add_a_section')}</h2>
        <button type="button" aria-label={t('sections.Chooser.close')} onClick={close}>×</button>
        <input class="g-input" type="search" aria-label={t('sections.Chooser.search_sections')} placeholder={t('sections.Chooser.search_for_example_prices')} value={query} onInput={(e) => search(e.currentTarget.value)} />
        <p>{t('sections.Chooser.they_take_the_colours_and')}</p>
      </header>
      {refused && <p role="alert">{t('sections.Chooser.this_section_could_not_be')}</p>}
      {found.length ? (
        <ul>
          {found.map(({ id, name, about }) => {
            const missing = own?.missing.includes(id);
            return (
              <li key={id}>
                <button type="button" disabled={missing} aria-describedby={`section-${id}`} onClick={() => add(id)}>
                  <span class="section-shown" aria-hidden="true">
                    <iframe src={`/api/editor${base}/${id}/preview`} title="" loading="lazy" tabIndex={-1} />
                  </span>
                  <strong>{name}</strong>
                </button>
                <small id={`section-${id}`}>{missing ? t('sections.Chooser.you_need_a_list_of') : about}</small>
              </li>
            );
          })}
        </ul>
      ) : (
        <p role="status">{t('sections.Chooser.no_section_fits_these_words')}</p>
      )}
    </dialog>
  );
}
