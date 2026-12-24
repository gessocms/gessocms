import { icons } from 'virtual:icons';
import { useId, useState } from 'preact/hooks';
import './blocks.css';
import { t } from '../words';

const ALL = Object.entries(icons).flatMap(([id, icon]) => (icon ? [{ id, ...icon, find: `${icon.name} ${icon.search ?? ''}`.toLowerCase() }] : []));

/** The drawing of an icon, as it is published. */
function Drawing({ id }: { id: string }) {
  const icon = icons[id];
  if (!icon) return null;
  const mark = icon.sites?.length ? 'is-mark' : undefined;
  // From the registry of icons, never from a page.
  return <svg class={mark} viewBox="0 0 24 24" width="24" height="24" aria-hidden="true" dangerouslySetInnerHTML={{ __html: icon.draw }} />;
}

/** Every icon, with a search. Loaded on demand as `assets/iconPicker.js`. */
export function IconPicker({ value, disabled, onPick }: { value: string; disabled: boolean; onPick: (id: string) => void }) {
  const [open, show] = useState(false);
  const [query, search] = useState('');
  const id = useId();
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found = ALL.filter((icon) => words.every((word) => icon.find.includes(word)));
  return (
    <div class="icon-field">
      <div class="d-row">
        <span>{t('blocks.IconPicker.icon')}</span>
        <button type="button" class="icon-now" disabled={disabled} aria-expanded={open} aria-controls={open ? id : undefined} onClick={() => show(!open)}>
          <Drawing id={value} />
          <span>{icons[value]?.name ?? t('blocks.IconPicker.choose_an_icon')}</span>
        </button>
      </div>
      {open && (
        <div id={id}>
          <input class="g-input" type="search" aria-label={t('blocks.IconPicker.search_icons')} placeholder={t('blocks.IconPicker.search_for_example_phone')} value={query} onInput={(e) => search(e.currentTarget.value)} />
          {found.length ? (
            <div class="icon-grid" role="group" aria-label={t('blocks.IconPicker.icons')}>
              {found.map((icon) => (
                <button key={icon.id} type="button" title={icon.name} aria-label={icon.name} aria-pressed={icon.id === value} onClick={() => onPick(icon.id)}>
                  <Drawing id={icon.id} />
                </button>
              ))}
            </div>
          ) : (
            <p class="d-note" role="status">{t('blocks.IconPicker.no_icon_fits_these_words')}</p>
          )}
        </div>
      )}
    </div>
  );
}
