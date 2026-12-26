import { useEffect, useMemo, useState } from 'preact/hooks';
import { allCollections } from '../collections/collectionList';
import { host } from '../panels/design/host';
import type { Node, Op } from '../state/types';
import { Button, Dialog } from '../ui/controls';
import { Problem, useLoaded } from '../ui/loaded';
import { t } from '../words';
import { ALL, inWords, read, type Overview, type Where as At } from './model';
import { PlaceUse } from './PlaceUse';
import { isSaid, Where } from './Where';
import './locations.css';

const MAX_NAME = 40;
/** Facts that a text can name in braces. */
const PLAIN = ['text', 'longtext', 'phone', 'email', 'number', 'select', 'url'];
type Prop = 'local' | 'called' | 'where';

/** What a block of the layout of the locations is for each of them: the same, theirs to change, or a place for sections of their own. */
export function Rules({ node, canEdit }: { node: Node; canEdit: boolean }) {
  const { store, useDoc } = host();
  const site = useDoc((s) => s.page?.siteId) ?? '';
  const page = useDoc((s) => s.page?.id);
  const part = useDoc((s) => s.page?.kind === 'part');
  const [on, set] = useState(false);
  useEffect(() => {
    let live = true;
    if (site) allCollections(site).then((all) => live && set(all.some((c) => c.chain === 'locations' && (part || c.template_page_id === page))), () => {});
    return () => { live = false; };
  }, [site, page, part]);
  const [choosing, choose] = useState(false);
  if (!on || node.kind === 'page') return null;
  const props = node.props as { local?: 'free' | 'place'; called?: string; where?: At };
  const write = (prop: Prop, value: unknown) => store.apply([(value === undefined ? { op: 'unset', id: node.id, prop } : { op: 'set', id: node.id, prop, value }) as unknown as Op]);
  const holds = node.kind === 'section' || node.kind === 'container';
  return (
    <details class="d-sec" open>
      <summary>{t('locations.Design.title')}</summary>
      <label class="d-row">
        <span>{t('locations.Design.who')}</span>
        <select class="g-select" disabled={!canEdit} value={props.local ?? ''} onChange={(event) => write('local', event.currentTarget.value || undefined)}>
          <option value="">{t('locations.Design.fixed')}</option>
          <option value="free">{t('locations.Design.free')}</option>
          {(holds || props.local === 'place') && <option value="place">{t('locations.Design.place')}</option>}
        </select>
      </label>
      {props.local === 'place' && (
        <label class="d-row">
          <span>{t('locations.Design.name')}</span>
          <input class="g-input" data-doc-input maxLength={MAX_NAME} disabled={!canEdit} value={props.called ?? ''} placeholder={t('locations.Parts.place')}
            onChange={(event) => write('called', event.currentTarget.value.trim() || undefined)} />
        </label>
      )}
      {props.local === 'place' && <PlaceUse site={site} id={node.id} />}
      <Shown site={site} where={props.where} canEdit={canEdit} open={choosing} choose={choose} change={(where) => write('where', where)} />
    </details>
  );
}

/** Where a block shows. The locations are read only when somebody asks. */
function Shown({ site, where, canEdit, open, choose, change }: { site: string; where?: At; canEdit: boolean; open: boolean; choose: (open: boolean) => void; change: (where?: At) => void }) {
  const all = useLoaded(async (signal) => (where || open ? read<Overview>(site, '', signal) : undefined), [site, open, !!where]);
  const [draft, set] = useState<At>(ALL);
  const said = !where || where.how === 'all' ? t('locations.model.all') : all.value ? inWords(where, all.value.groups, all.value.rows) : '…';
  const facts = useMemo(() => all.value?.fields.filter(({ type, key }) => PLAIN.includes(type) && key !== 'parts').map(({ key }) => `{${key}}`), [all.value]);
  return (
    <>
      <div class="d-row">
        <span>{t('locations.Design.where')}</span>
        <button type="button" class="d-link" disabled={!canEdit} onClick={() => { set(where ?? ALL); choose(true); }}>{said}</button>
      </div>
      {open && (
        <Dialog title={t('locations.Design.where')} onDismiss={() => choose(false)}>
          <form class="stack" onSubmit={(event) => { event.preventDefault(); change(draft.how === 'all' ? undefined : draft); choose(false); }}>
            {all.error && <Problem retry={all.reload}>{all.error}</Problem>}
            {all.value && <Where value={draft} onChange={set} groups={all.value.groups} rows={all.value.rows} label={t('locations.ChangeForm.where')} />}
            {!!facts?.length && <small>{t('locations.Design.values', { names: facts.join(' ') })}</small>}
            <div class="confirm-actions">
              <Button onClick={() => choose(false)}>{t('locations.Parts.cancel')}</Button>
              <Button variant="primary" type="submit" disabled={!all.value || !isSaid(draft)}>{t('locations.Parts.save')}</Button>
            </div>
          </form>
        </Dialog>
      )}
    </>
  );
}
