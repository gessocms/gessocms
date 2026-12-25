import { useEffect, useRef, useState } from 'preact/hooks';
import { request } from '../api/request';
import { firstWords } from '../layers/acts';
import { host } from '../panels/design/host';
import type { Node, NodeId, SectionTexts } from '../state/types';
import { useLoaded } from '../ui/loaded';
import SECTIONS from 'virtual:sections';
import './chooser.css';
import { t } from '../words';

/** What this site puts into a section by itself, and the sections it has nothing for yet. */
interface Own {
  texts: Record<string, SectionTexts>;
  missing: string[];
}

/** The blocks of all sections, `assets/sectionTrees.js`. They are on their way while somebody looks. */
type Trees = typeof import('./catalogue');
let trees: Trees | undefined;
const loadTrees = async (): Promise<Trees> => {
  const url = './sectionTrees.js';
  return trees ??= await (import.meta.env.DEV ? import('./catalogue') : import(/* @vite-ignore */ url)) as Trees;
};

const ALL = SECTIONS.map((section) => ({ ...section, find: `${section.name} ${section.about} ${section.search}`.toLowerCase() }));

/** One section, small. A page of its own, so it is there only once it is almost in sight: what browsers call lazy would load nearly all of them at once. */
function Preview({ src }: { src: string }) {
  const box = useRef<HTMLSpanElement>(null);
  const [near, come] = useState(false);
  useEffect(() => {
    const seen = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      seen.disconnect();
      come(true);
    }, { root: box.current!.closest('dialog'), rootMargin: '200px' });
    seen.observe(box.current!);
    return () => seen.disconnect();
  }, []);
  return <span ref={box} class="section-shown" aria-hidden="true">{near && <iframe src={src} title="" tabIndex={-1} />}</span>;
}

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
  useEffect(() => {
    dialog.current?.showModal();
    loadTrees().catch(() => {});
  }, []);
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = ALL.filter((section) => words.every((word) => section.find.includes(word)));
  // Together under what they are for. Somebody who searches wants the few that fit.
  const groups = words.length ? [''] : [...new Set(ALL.map((section) => section.group))];
  const add = async (id: string) => {
    // Without waiting when they are here: a phone shows its keyboard only within the tap itself.
    if (!trees) await loadTrees().catch(() => {});
    // Closed in the meantime.
    if (!dialog.current) return;
    const op = trees?.sectionOp(root, selection, id, own?.texts[id]);
    if (!op) return refuse(true);
    if (above) op.index = Math.max(op.index! - 1, 0);
    const { store } = host();
    const first = ((onAdded && firstWords(op.node)) || op.node).id;
    // Nothing behind a dialog that is still open can take the focus.
    dialog.current.close();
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
      {groups.map((group) => (
        <section key={group} aria-label={group || undefined}>
          {group && <h3>{group}</h3>}
          <ul>
            {found.filter((section) => !group || section.group === group).map(({ id, name, about }) => {
              const missing = own?.missing.includes(id);
              return (
                <li key={id}>
                  <button type="button" disabled={missing} aria-describedby={`section-${id}`} onClick={() => void add(id)}>
                    <Preview src={`/api/editor${base}/${id}/preview`} />
                    <strong>{name}</strong>
                  </button>
                  <small id={`section-${id}`}>{missing ? t('sections.Chooser.you_need_a_list_of') : about}</small>
                </li>
              );
            })}
          </ul>
        </section>
      ))}
      {!found.length && <p role="status">{t('sections.Chooser.no_section_fits_these_words')}</p>}
    </dialog>
  );
}
