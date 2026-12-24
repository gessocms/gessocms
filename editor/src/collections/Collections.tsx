import { useEffect } from 'preact/hooks';
import { Skeleton } from '../ui/kit';
import { LoadError, startAgain, useScreen } from '../ui/loaded';
import { Screen } from '../ui/Screen';
import { useSearch } from '../ui/route';
import { Home } from './Home';
import type { Collection } from './model';
import { Notices } from '../ui/notice';
import './collections.css';
import { t } from '../words';

const loadList = (): Promise<typeof import('./ItemList')> => {
  const url = './items.js';
  return import.meta.env.DEV ? import('./ItemList') : import(/* @vite-ignore */ url);
};
const loadItem = (): Promise<typeof import('./ItemEditor')> => {
  const url = './item.js';
  return import.meta.env.DEV ? import('./ItemEditor') : import(/* @vite-ignore */ url);
};
const loadSchema = (): Promise<typeof import('./Schema')> => {
  const url = './schema.js';
  return import.meta.env.DEV ? import('./Schema') : import(/* @vite-ignore */ url);
};

function Waiting({ failed }: { failed: boolean }) {
  return (
    <Screen>
      {failed ? <LoadError retry={startAgain}>{t('collections.Collections.couldnt_open_this_screen')}</LoadError> : <Skeleton rows label={t('collections.Collections.opening')} />}
    </Screen>
  );
}

function List(props: { siteId: string; id: string }) {
  const { screen, failed } = useScreen(loadList);
  return screen ? <screen.ItemList {...props} /> : <Waiting failed={failed} />;
}

function Item(props: { siteId: string; id: string; collectionId?: string }) {
  const { screen, failed } = useScreen(loadItem);
  return screen ? <screen.ItemEditor {...props} /> : <Waiting failed={failed} />;
}

function Schema(props: { siteId: string; id: string; show: string }) {
  const { screen, failed } = useScreen(loadSchema);
  return screen ? <screen.Schema {...props} /> : <Waiting failed={failed} />;
}

/** Everything about collections and their items. The address says which part. `more`: the list of those that have no entry in the menu. */
export function Collections({ siteId, more }: { siteId: string; more?: Collection[] }) {
  const params = new URLSearchParams(useSearch());
  const fresh = params.get('new');
  const item = params.get('item') ?? fresh;
  const collection = params.get('collection');
  const show = params.get('show');
  useEffect(() => {
    if (!item && !collection) document.title = `${more ? t('pages.menu.more') : t('pages.settingsTabs.collections')} · gesso.`;
  }, [item, collection, more]);
  return (
    <div class="collections">
      {item ? (
        // The same screen before and after the server knows of the item: only the address changes.
        <Item key={item} siteId={siteId} id={item} collectionId={(fresh && collection) || undefined} />
      ) : collection ? (
        show === 'fields' || show === 'settings' ? (
          <Schema key={collection} siteId={siteId} id={collection} show={show} />
        ) : (
          <List key={collection} siteId={siteId} id={collection} />
        )
      ) : (
        <Home siteId={siteId} more={more} />
      )}
      <Notices />
    </div>
  );
}

