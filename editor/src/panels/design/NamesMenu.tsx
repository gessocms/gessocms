import { can } from '../../state/role';
import type { Anchor } from './anchor';
import { Popover } from './Popover';
import type { Choice } from './style';
import { t } from '../../words';

/** The names of the site that fit a field, with what each of them stands for. */
export function NamesMenu({ label, names, value, anchor, choose, close }: {
  label: string;
  names: readonly Choice[];
  value: string;
  anchor: Anchor;
  choose: (css: string) => void;
  close: () => void;
}) {
  return (
    <Popover label={label} anchor={anchor} filled close={close}>
      <header><strong>{label}</strong><button type="button" class="bind-close" aria-label={t('panels.design.fields.close')} onClick={close}>×</button></header>
      <div class="bind-list">
        {names.map((name) => (
          <button type="button" key={name.css} class="bind-option" aria-current={name.css === value || undefined}
            onClick={() => (close(), choose(name.css))}>
            <span>{name.value.startsWith('#') && <i class="d-dot" style={{ background: name.value }} />}{name.name}</span>
            <small>{name.shown ?? name.value}</small>
          </button>
        ))}
      </div>
      {can('manageAppearance') && globalThis.__gesso?.store.getState().page && <footer><small>{t('panels.design.fields.change_one_and_it_changes')} <a href="?tab=Themes">{t('panels.design.fields.colours_and_fonts')}</a></small></footer>}
    </Popover>
  );
}
