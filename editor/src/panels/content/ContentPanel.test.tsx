// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { expect, it } from 'vitest';
import type { Collection, ContentApi, Item } from './api';
import { ItemRow } from './ContentPanel';

const field = { id: 'f', collection_id: 'c', name: 'Title', key: 'title', type: 'text', required: true, position: 0 };
const collection = { id: 'c', site_id: 's', name: 'Posts', slug: 'posts', fields: [field] } as Collection;
const item: Item = {
  id: 'i', collection_id: 'c', slug: 'hello', data: { title: 'Hello' },
  status: 'draft', updated_at: 1, revision: 1, seo: {},
};

it('keeps what is typed in one cell while another cell is being saved', async () => {
  const table = document.createElement('tbody');
  const show = (now: Item) =>
    act(() =>
      render(
        <ItemRow api={{} as ContentApi} siteId="s" item={now} collection={collection} canEdit error={null}
          onSaved={() => undefined} onOpen={() => undefined} onError={() => undefined} />,
        table,
      ),
    );
  await show(item);
  const [title, slug] = table.querySelectorAll('input');
  await act(() => {
    slug!.value = 'hello-again';
    slug!.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await show({ ...item, data: { title: 'Hello there' }, revision: 2 });
  expect([title!.value, slug!.value]).toEqual(['Hello there', 'hello-again']);
  await show({ ...item, slug: 'theirs', revision: 3 });
  expect(slug!.value).toBe('theirs');
});
