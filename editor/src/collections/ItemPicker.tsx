import { useEffect, useId, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { can, everywhere } from '../state/role';
import { createItem, pickItems } from './api';
import { useCollections } from './collectionList';
import { CROSS, Icon } from './Icon';
import { itemUrl, lower, OUTSIDE, singular, STATES, titleField, type Choice } from './model';
import './fields.css';
import { Problem } from '../ui/loaded';
import { t } from '../words';

const PAUSE_MS = 160;

/** Search the items of a collection and choose one, by mouse or keyboard. */
export function ItemSearch({ siteId, slug, label, not = [], onPick, disabled, creates = true, id, invalid, describedBy, onEmptyBack }: {
  siteId: string;
  /** The collection to choose from. */
  slug: string;
  label: string;
  /** Items that are chosen already. */
  not?: string[];
  onPick: (choice: Choice) => void;
  disabled?: boolean;
  /** Offer to make an item with the name that was typed. */
  creates?: boolean;
  id?: string;
  invalid?: boolean;
  describedBy?: string;
  /** Backspace was pressed with nothing typed. */
  onEmptyBack?: () => void;
}) {
  const list = useId();
  const [text, type] = useState('');
  const [open, show] = useState(false);
  const [found, find] = useState<{ q: string; items: Choice[]; next: string | null }>();
  const [error, fail] = useState('');
  const [active, move] = useState(0);
  const [busy, wait] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const target = useCollections(siteId)?.find((c) => c.slug === slug);
  const q = text.trim();

  useEffect(() => {
    if (!open) return;
    const abort = new AbortController();
    const timer = setTimeout(() => {
      pickItems(siteId, slug, q, null, abort.signal).then(
        (page) => {
          find({ q, ...page });
          fail('');
          move(0);
        },
        (cause) => abort.signal.aborted || fail(messageOf(cause)),
      );
    }, found ? PAUSE_MS : 0);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [open, q, slug, siteId]);

  const items = (found?.items ?? []).filter((item) => !not.includes(item.id));
  const titled = target && titleField(target);
  const canMake = creates && can('edit') && everywhere() && !!q && found?.q === q && titled?.type === 'text'
    && !items.some((item) => item.title.toLowerCase() === q.toLowerCase());
  const size = items.length + (canMake ? 1 : 0);

  function pick(choice: Choice) {
    onPick(choice);
    type('');
    show(false);
    input.current?.focus();
  }
  async function make() {
    if (!target || !titled) return;
    wait(true);
    fail('');
    try {
      const { id: made, collection_id, title, slug: address, state } = await createItem(target.id, { [titled.key]: q });
      pick({ id: made, collection_id, title, slug: address, state });
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  async function more() {
    if (!found?.next) return;
    const page = await pickItems(siteId, slug, found.q, found.next).catch((cause) => void fail(messageOf(cause)));
    if (page) find({ q: found.q, items: [...found.items, ...page.items], next: page.next });
  }
  const at = (index: number) => `${list}-${index}`;
  useEffect(() => {
    if (open) document.getElementById(at(active))?.scrollIntoView({ block: 'nearest' });
  }, [active, open]);

  return (
    <div
      ref={box}
      class="item-search"
      onFocusOut={(event) => {
        if (!box.current?.contains(event.relatedTarget as Node | null)) show(false);
      }}
    >
      <input
        ref={input}
        id={id}
        class="g-input"
        type="text"
        role="combobox"
        aria-label={label}
        aria-expanded={open}
        aria-controls={list}
        aria-autocomplete="list"
        aria-activedescendant={open && size ? at(active) : undefined}
        aria-invalid={invalid || undefined}
        aria-describedby={describedBy}
        autocomplete="off"
        placeholder={target ? t('collections.ItemPicker.search', { name: lower(target.name) }) : t('collections.ItemPicker.search_2')}
        disabled={disabled || busy}
        value={text}
        onFocus={() => show(true)}
        onClick={() => show(true)}
        onInput={(event) => {
          type(event.currentTarget.value);
          show(true);
        }}
        onKeyDown={(event) => {
          if (event.key === 'Escape' && open) {
            event.preventDefault();
            event.stopPropagation();
            show(false);
          } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            event.preventDefault();
            if (!open) show(true);
            else if (size) move((active + (event.key === 'ArrowDown' ? 1 : size - 1)) % size);
          } else if (event.key === 'Enter' && open) {
            event.preventDefault();
            // The answer to an earlier text must not be taken for this one.
            if (found?.q !== q) return;
            if (items[active]) pick(items[active]);
            else if (canMake) void make();
          } else if (event.key === 'Backspace' && !text) onEmptyBack?.();
        }}
      />
      {open && (
        <div class="item-search-list">
          <ul id={list} role="listbox" aria-label={label}>
            {items.map((item, i) => (
              <li key={item.id} id={at(i)} role="option" aria-selected={active === i} onPointerDown={(e) => e.preventDefault()} onClick={() => pick(item)}>
                <span>{item.title}</span>
                {item.state !== 'published' && item.state !== 'outside' && <small>{STATES[item.state]}</small>}
              </li>
            ))}
            {canMake && (
              <li id={at(items.length)} role="option" aria-selected={active === items.length} class="make" onPointerDown={(e) => e.preventDefault()} onClick={() => void make()}>
                <span>{t('collections.ItemPicker.create', { q })}</span>
                <small>{t('collections.ItemPicker.new_as_a_draft', { target: lower(singular(target!)) })}</small>
              </li>
            )}
          </ul>
          {error ? <Problem>{error}</Problem>
            : !found ? <p role="status">{t('collections.ItemPicker.searching')}</p>
            : !size && <p role="status">{q ? t('collections.ItemPicker.nothing_called', { q }) : target && !target.items ? t('collections.ItemPicker.no_yet_type_a_name', { name: lower(target.name) }) : t('collections.ItemPicker.nothing_more_to_choose')}</p>}
          {found?.next && (
            <button type="button" class="g-button g-button--ghost" onPointerDown={(e) => e.preventDefault()} onClick={() => void more()}>
              {t('collections.ItemPicker.show_more')}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** An item that was chosen, with a way to it and a way to take it out. */
export function ChosenItem({ choice, id, remove, disabled }: { choice?: Choice; id: string; remove: () => void; disabled?: boolean }) {
  // It is there, and only for others to see: whoever takes it out could not put it back.
  if (choice?.state === 'outside') return <span class="chosen">{OUTSIDE}</span>;
  const name = choice?.title ?? t('collections.ItemPicker.missing_item');
  return (
    <span class={choice && choice.state !== 'trashed' ? 'chosen' : 'chosen is-missing'}>
      {choice ? <a href={itemUrl(id)} target="_blank" title={t('collections.ItemPicker.open_in_a_new_tab')}>{name}</a> : <span>{name}</span>}
      {choice && choice.state !== 'published' && choice.state !== 'changed' && <small>{STATES[choice.state]}</small>}
      {!disabled && (
        <button type="button" aria-label={t('collections.ItemPicker.remove', { name })} onClick={remove}>
          <Icon path={CROSS} size={13} />
        </button>
      )}
    </span>
  );
}
