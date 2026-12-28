import { can } from '../state/role';
import { useBuildMode } from '../pages/mode';
import { useEffect, useState } from 'preact/hooks';
import { useNames } from '../look/site';
import type { GessoHost } from '../state';
import { loadChoices } from '../blocks/addons';
import { choiceOf, CHOICES, type Choice } from '../blocks/menu';
import { partNode } from '../parts/ops';
import { loadParts, type SharedPart } from '../parts/parts';
import { AddSection } from '../sections/AddSection';
import { insertOp, makeBlock, removeOp } from './blocks';
import { MakePart } from './MakePart';
import { t } from '../words';

function host(): GessoHost {
  const h = globalThis.__gesso;
  if (!h) throw new Error(t('layers.EditTools.gesso_not_booted'));
  return h;
}

export function EditTools({ named }: { named: () => void }) {
  const h = host();
  const page = h.useDoc((s) => s.page);
  const selection = h.useDoc((s) => s.selection);
  const writer = can('edit');
  const [kind, setKind] = useState('');
  const build = useBuildMode() && can('design');
  const [parts, setParts] = useState<SharedPart[]>([]);
  const [others, bring] = useState<Choice[]>([]);
  const [asking, ask] = useState(false);
  const site = page?.siteId;
  useEffect(() => {
    if (!writer || !site || !build) return;
    const c = new AbortController();
    setParts([]);
    // Without them the blocks can still be added.
    loadParts(site, [], c.signal).then((all) => c.signal.aborted || setParts(all), () => {});
    loadChoices(site).then((all) => {
      if (c.signal.aborted) return;
      bring(all);
      if (all.length) named();
    }, () => {});
    return () => c.abort();
  }, [writer, site, build]);
  const names = useNames(build ? site : undefined);
  const [Quick, setQuick] = useState<typeof import('./QuickEdit').QuickEdit>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    if (build || Quick) return;
    const url = './quick.js';
    void (import.meta.env.DEV ? import('./QuickEdit') : import(/* @vite-ignore */ url))
      .then(m => setQuick(() => m.QuickEdit), () => fail(true));
  }, [build, Quick]);
  if (!page) return null;
  if (!build) return Quick ? <Quick root={page.root} selection={selection} writer={writer} /> :
    failed ? <p role="alert">{t('layers.EditTools.couldnt_load_page_content_try')}</p>
      : <div class="panel-wait" role="status" aria-label={t('layers.EditTools.loading_content')}><i /><i /><i /></div>;
  const canRemove = writer && selection !== null && selection !== page.root.id;
  const node = canRemove ? h.findNode(page.root, selection) : undefined;
  // A part cannot stand in itself. The server refuses a longer way round.
  const elsewhere = parts.filter(({ id }) => id !== page.id);
  const from = (of: Choice['kind']) => others.filter((one) => one.kind === of).map(({ id, name }) => <option key={id} value={id}>{name}</option>);
  const [added, outside] = [from('addon'), from('embed')];
  const section = node?.kind === 'section' || node?.kind === 'container' ? node : undefined;
  return (
    <div class="layers-tools">
      <label class="layers-add">
        {t('layers.EditTools.add')}
        <select
          aria-label={t('layers.EditTools.add_block')}
          disabled={!writer}
          value={kind}
          onChange={(e) => {
            const v = e.currentTarget.value;
            setKind('');
            const { page: now, selection: at } = h.store.getState();
            const root = now?.root ?? page.root;
            const choice = choiceOf(v) ?? others.find(({ id }) => id === v);
            const node = v.startsWith('part:') ? partNode(v.slice(5)) : choice ? makeBlock(choice.kind, undefined, choice.start) : null;
            const op = node && insertOp(root, at, node);
            if (!op) return;
            h.store.apply([op]);
            h.store.select(node.id);
          }}
        >
          <option value="">{t('layers.EditTools.block')}</option>
          {CHOICES.filter(({ kind }) => (kind !== 'modes' || names?.own.dark === 'choice') && (kind !== 'languages' || page.lang)).map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          {added.length > 0 && <optgroup label={t('layers.EditTools.from_add_ons')}>{added}</optgroup>}
          {outside.length > 0 && <optgroup label={t('layers.EditTools.from_other_services')}>{outside}</optgroup>}
          {elsewhere.length > 0 && (
            <optgroup label={t('layers.EditTools.shared_parts')}>
              {elsewhere.map((part) => <option key={part.id} value={'part:' + part.id}>{part.name}</option>)}
            </optgroup>
          )}
        </select>
      </label>
      {writer && site && <AddSection class="text-btn" root={page.root} selection={selection} site={site} />}
      <button type="button" class="text-btn" aria-label={t('layers.EditTools.remove_block')} disabled={!canRemove} onClick={() => {
        const id = h.store.getState().selection;
        const root = h.store.getState().page?.root;
        if (!id || !root) return;
        const op = removeOp(root, id);
        if (op) h.store.apply([op]);
        else h.act?.({ what: 'remove', id });
      }}>
        {t('layers.EditTools.remove')}
      </button>
      {section && site && writer && (
        <button type="button" class="text-btn" onClick={() => ask(true)}>{t('layers.EditTools.make_a_shared_part')}</button>
      )}
      {asking && section && site && <MakePart siteId={site} node={section} close={() => ask(false)} />}
    </div>
  );
}

addEventListener('keydown', (e) => {
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.key.toLowerCase() !== 'y') return;
  const el = e.target;
  if (!(el instanceof HTMLElement)) return;
  const tag = el.tagName;
  if (el.isContentEditable || ((tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') && !el.closest('[data-doc-input]'))) return;
  e.preventDefault();
  host().store.redo();
});
