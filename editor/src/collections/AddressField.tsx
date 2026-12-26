import { useEffect, useRef, useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { Button, Input } from '../ui/controls';
import { checkAddress, type Address } from './api';
import { t } from '../words';

const PAUSE_MS = 350;

/** Roughly how an address is made from a title, to see whether one still follows it. */
export function followsTitle(slug: string, title: string): boolean {
  if (!slug) return true;
  slug = placeOfItem(null, slug).own;
  const plain = title.normalize('NFKD').replace(/[\p{M}'’]/gu, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-+|-+$/g, '');
  return !!plain && (slug === plain || (slug.startsWith(plain + '-') && /^\d+$/.test(slug.slice(plain.length + 1))));
}

/** The address of an item is kept with the folder of its language in front, `pt-br/ola`, and stands there on the site: `/pt-br/blog/ola/`. */
export function placeOfItem(route: string | null, slug: string): { before: string; own: string } {
  const [own, folder] = slug.split('/').reverse();
  return { before: `/${[folder, route].filter(Boolean).map((part) => part + '/').join('')}`, own: own ?? '' };
}

/** While an item was never live, its address follows its title. */
export function useAddress({ collection, item, title, slug, follow, set }: {
  collection: string;
  item: string;
  title: string;
  slug: string;
  follow: boolean;
  set: (slug: string) => void;
}): void {
  const first = useRef(title);
  useEffect(() => {
    // Opening an item changes nothing, only typing does.
    if (!follow || !title.trim() || title === first.current) return;
    const abort = new AbortController();
    const timer = setTimeout(() => {
      checkAddress(collection, title, item, abort.signal).then(
        ({ slug: free }) => free && free !== slug && set(free),
        () => {},
      );
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [title, follow]);
}

/** The last part of the address. It is saved when nothing stands in its way. */
export function AddressField({ collection, item, route, slug, live, before, set, disabled, problem, follow, onFollow }: {
  collection: string;
  item: string;
  route: string | null;
  slug: string;
  /** The address that visitors use now. */
  live?: string;
  /** It was on the site, and is not now. */
  before: boolean;
  set: (slug: string) => void;
  disabled: boolean;
  problem?: string;
  /** Whether it changes with the title. */
  follow: boolean;
  onFollow?: () => void;
}) {
  // The folder of its language stays, so it stands in front and nobody types it.
  const { before: folder, own: last } = placeOfItem(route, slug);
  const own = (address: string) => placeOfItem(route, address).own;
  const [text, type] = useState(last);
  const [found, find] = useState<Address>();
  const [error, fail] = useState('');
  const editing = useRef(false);
  useEffect(() => {
    if (!editing.current) type(last);
  }, [slug]);
  const open = text.trim() !== last;
  useEffect(() => {
    find(undefined);
    fail('');
    if (!editing.current || !open || !text.trim()) return;
    const abort = new AbortController();
    const timer = setTimeout(() => {
      checkAddress(collection, text, item, abort.signal).then(
        (answer) => {
          find(answer);
          if (!answer.problem && answer.slug === answer.wanted) set(answer.slug);
        },
        (cause) => abort.signal.aborted || fail(messageOf(cause)),
      );
    }, PAUSE_MS);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [text]);
  const taken = found && (found.problem || found.slug !== found.wanted);
  const use = (next: string) => {
    editing.current = false;
    type(own(next));
    set(next);
  };
  return (
    <div class="item-field" data-field="$slug">
      <label for="field-address">{t('collections.AddressField.address')}</label>
      <span class="address-input">
        {route !== null && <span aria-hidden="true">{folder}</span>}
        <Input id="field-address" value={text} disabled={disabled} spellcheck={false} autocapitalize="off" autocomplete="off"
          aria-describedby="field-address-note" aria-invalid={!!(taken || problem) || undefined}
          onInput={(e) => {
            editing.current = true;
            type(e.currentTarget.value);
          }}
          onBlur={() => {
            // What could not be used stays, with the reason. Everything else shows as it is saved.
            if (!taken && !error) {
              if (found && !found.problem) type(own(found.slug));
              else if (!text.trim()) type(last);
              editing.current = false;
            }
          }} />
      </span>
      <small id="field-address-note" class={taken || problem || error ? 'field-error' : 'field-help'} role="status">
        {error ? t('collections.AddressField.could_not_check_this_address', { error })
          : taken ? (
            <>
              {found.problem ?? t('collections.AddressField.something_else_has_this_address')} {t('collections.AddressField.not_saved')}{' '}
              {found.slug && found.slug !== slug && <Button variant="ghost" onClick={() => use(found.slug)}>{t('collections.AddressField.use', { slug: own(found.slug) })}</Button>}
            </>
          )
          : problem ? problem
          : live !== undefined && live !== slug ? t('collections.AddressField.visitors_find_it_at_until', { live: folder + own(live) + '/' })
          : before ? t('collections.AddressField.the_address_it_had_on')
          : follow && slug ? t('collections.AddressField.follows_the_title_until_you')
          : found ? t('collections.AddressField.free_saved') : ''}
      </small>
      {!disabled && !follow && onFollow && live === undefined && (
        <Button variant="ghost" class="address-follow" onClick={() => {
          editing.current = false;
          onFollow();
        }}>{t('collections.AddressField.make_it_from_the_title')}</Button>
      )}
    </div>
  );
}
