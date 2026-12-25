import { useEffect, useState } from 'preact/hooks';
import { blockName, blockOf } from '../blocks/registry';
import { idFor } from '../look/names';
import { host } from '../panels/design/host';
import type { Node, Shared, Variant } from '../state/types';
import { Button, Dialog, Input, Select } from '../ui/controls';
import { announce } from '../ui/notice';
import { lensOf, sharedOp, variantsOf, variantsPatch, withLook } from './looks';
import './making.css';
import { t } from '../words';

/** The same limits as in gesso-core's parts.rs. */
const MAX_LOOKS = 8;
const MAX_NAME = 40;
const ADD = '+';

/** Which look of a shared part is shown and changed, in the bar above it. */
export function Looks() {
  const { store, useDoc } = host();
  const root = useDoc((s) => s.page?.root);
  const lens = useDoc((s) => s.lens);
  const looks = variantsOf(root);
  const [asking, ask] = useState<'add' | 'rename'>();
  const now = looks.find(({ id }) => id === lens?.id);
  const wear = (look?: Variant) => {
    store.set({ lens: look ? lensOf(look.id) : null });
    announce(look ? t('parts.Making.now_you_change_the_look', { name: look.name }) : t('parts.Making.now_you_change_the_usual'));
  };
  // Undo can take away the look that is shown.
  useEffect(() => {
    if (lens && !now) store.set({ lens: null });
  }, [lens, now]);
  if (!root) return null;
  const save = (name: string) => {
    if (asking === 'rename' && now) store.apply(variantsPatch(root, looks.map((look) => (look === now ? { ...look, name } : look))));
    else {
      const look = { id: idFor(name, looks.map(({ id }) => id)), name };
      store.apply(variantsPatch(root, [...looks, look]));
      wear(look);
    }
    ask(undefined);
  };
  const remove = () => {
    if (!now) return;
    store.set({ lens: null });
    store.apply(variantsPatch(root, looks.filter((look) => look !== now)));
    announce({ text: t('parts.Making.the_look_is_gone_places', { name: now.name }), action: { label: t('parts.Making.undo'), run: () => store.undo() } });
  };
  return (
    <span class="part-looks">
      <label>
        {t('parts.Making.look')}
        <Select aria-label={t('parts.Making.look')} value={now?.id ?? ''} onChange={(e) => {
          const { value } = e.currentTarget;
          if (value !== ADD) return wear(looks.find(({ id }) => id === value));
          e.currentTarget.value = now?.id ?? '';
          ask('add');
        }}>
          <option value="">{t('parts.Making.usual_look')}</option>
          {looks.map(({ id, name }) => <option key={id} value={id}>{name}</option>)}
          <option value={ADD} disabled={looks.length >= MAX_LOOKS}>{t('parts.Making.add_a_look')}</option>
        </Select>
      </label>
      {now && <>
        <Button variant="ghost" onClick={() => ask('rename')}>{t('parts.Making.rename')}</Button>
        <Button variant="ghost" onClick={remove}>{t('parts.Making.remove_this_look')}</Button>
        <small>{t('parts.Making.colors_sizes_and_styles_you')}</small>
      </>}
      {asking && <Name title={asking === 'add' ? t('parts.Making.add_a_look_2') : t('parts.Making.rename_this_look')} start={asking === 'rename' ? now?.name : ''}
        taken={looks.filter((look) => asking === 'add' || look !== now).map(({ name }) => name)} save={save} close={() => ask(undefined)} />}
    </span>
  );
}

function Name({ title, start = '', taken, save, close }: { title: string; start?: string; taken: string[]; save: (name: string) => void; close: () => void }) {
  const [typed, type] = useState(start);
  const name = typed.trim();
  const twice = taken.some((other) => other.toLowerCase() === name.toLowerCase());
  return (
    <Dialog class="make-part" title={title} onDismiss={close}>
      <form onSubmit={(e) => (e.preventDefault(), name && !twice && save(name))}>
        {!start && <p>{t('parts.Making.a_look_is_the_same')}</p>}
        <label>
          {t('parts.Making.name')}
          <Input autoFocus required maxLength={MAX_NAME} value={typed} placeholder={t('parts.Making.dark')} aria-invalid={twice} onInput={(e) => type(e.currentTarget.value)} />
        </label>
        {twice && <p role="alert">{t('parts.Making.this_part_has_a_look')}</p>}
        <div class="confirm-actions">
          <Button onClick={close}>{t('parts.Making.cancel')}</Button>
          <Button variant="primary" type="submit" disabled={!name || twice}>{start ? t('parts.Making.rename') : title}</Button>
        </div>
      </form>
    </Dialog>
  );
}

const SAID = ['href', 'src', 'alt'];

/** What a block of a shared part leaves to the pages the part stands on. */
export function Leaves({ node, canEdit }: { node: Node; canEdit: boolean }) {
  const { store, useDoc } = host();
  const lens = useDoc((s) => s.lens);
  const looks = variantsOf(useDoc((s) => s.page?.root));
  const block = blockOf(node.kind);
  if (!block || node.kind === 'page') return null;
  const shared: Shared = node.props.shared ?? {};
  const look = looks.find(({ id }) => id === lens?.id);
  const worn = look && shared.looks?.[look.id];
  const inside = node.kind === 'part';
  /** It has words, a link or a picture that a page can say itself. */
  const says = inside || (!node.binding && (!!block.text || SAID.some((name) => name in block.props)));
  const write = (next: Shared) => {
    const said = Object.fromEntries(Object.entries(next).filter(([, value]) => value)) as Shared;
    store.apply([sharedOp(node.id, Object.keys(said).length ? said : undefined)]);
  };
  return (
    <details class="d-sec" open>
      <summary>{t('parts.Making.on_the_pages_that_use')}</summary>
      {(says || shared.hideable) && !(shared.fixed && !shared.hideable) && !inside && (
        <label class="d-row">
          <span>{t('parts.Making.its_name_there')}</span>
          <input class="g-input" data-doc-input maxLength={MAX_NAME} disabled={!canEdit} value={shared.name ?? ''} placeholder={blockName(node.kind)}
            onChange={(e) => write({ ...shared, name: e.currentTarget.value.trim() })} />
        </label>
      )}
      {says && (
        <label class="d-check">
          <input type="checkbox" checked={!shared.fixed} disabled={!canEdit} onChange={(e) => write({ ...shared, fixed: e.currentTarget.checked ? undefined : true })} />
          {inside ? t('parts.Making.pages_may_change_what_is') : t('parts.Making.pages_may_change_what_it')}
        </label>
      )}
      <label class="d-check">
        <input type="checkbox" checked={!!shared.hideable} disabled={!canEdit} onChange={(e) => write({ ...shared, hideable: e.currentTarget.checked || undefined })} />
        {t('parts.Making.pages_may_leave_it_out')}
      </label>
      {look && (
        <label class="d-check">
          <input type="checkbox" checked={!worn?.hidden} disabled={!canEdit} onChange={(e) => {
            const { hidden: _, ...rest } = worn ?? {};
            store.apply([sharedOp(node.id, withLook(shared, look.id, e.currentTarget.checked ? rest : { ...rest, hidden: true }))]);
          }} />
          {t('parts.Making.show_it_in_the_look', { name: look.name })}
        </label>
      )}
    </details>
  );
}
