/** What is still open on a site that visitors see: buttons that lead nowhere, words that are ours, a list nobody finds. */
import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf, request } from '../api/request';
import { store, stored } from '../collections/remember';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { follow } from '../ui/route';
import { withApproval } from './approvals';
import { tabUrl } from './settingsTabs';
import { listed, placeUrl, stillMadeUp, type Left } from './startLogic';
import './home.css';
import { t } from '../words';

interface Named {
  id: string;
  title: string;
  /** Null for a shared part, empty for the home page. */
  slug: string | null;
}
export interface Open {
  links: { page: Named; on: Named; says: string; prices: boolean }[];
  ours: { page: Named; texts: number; pictures: number }[];
  around: Left[];
  lists: Named[];
}

/** Lines that somebody does not want to read again. A button that leads nowhere is not one of them. */
const HIDDEN = 'gesso.reminders-hidden';
const hidden = (): string[] => [stored(HIDDEN) ?? []].flat() as string[];

const editUrl = ({ id }: Named) => `?page=${encodeURIComponent(id)}`;
const nameOf = ({ title, slug }: Named) => title || (slug === '' ? t('pages.start.the_home') : `/${slug ?? ''}`);

/** "12 texts and 4 pictures on “Home”" */
const amount = ({ page, texts, pictures }: Open['ours'][number]) =>
  t('pages.reminders.on', { list: stillMadeUp([...Array(texts).fill({ what: 'text' }), ...Array(pictures).fill({ what: 'picture' })]), page: nameOf(page) });

/** `list`: only whether visitors find this one, for the screen of its posts. */
export function Reminders({ siteId, list }: { siteId: string; list?: string }) {
  const { value, set } = useLoaded((signal) => request<Open>(`/sites/${encodeURIComponent(siteId)}/reminders`, { signal }), [siteId]);
  const [gone, go] = useState(hidden);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  if (!value) return null;
  const hide = (key: string) => {
    const next = [...hidden().filter((old) => old !== key), key].slice(-100);
    store(HIDDEN, next);
    go(next);
  };
  async function toMenu({ id, title, slug }: Named) {
    if (busy) return;
    wait(true);
    fail('');
    try {
      const path = `/sites/${encodeURIComponent(siteId)}/menu`;
      const saved = await withApproval('publish', null, async (headers) => {
        const menu = await request<{ revision: number; links: object[] }>(path);
        return request(path, { method: 'PUT', headers, body: { ...menu, links: [...menu.links, { label: title.slice(0, 60), href: `/${slug}/` }] } });
      });
      if (saved) {
        set({ ...value!, lists: value!.lists.filter((one) => one.id !== id) });
        announce(t('pages.reminders.in_menu', { list: title }));
      }
    } catch (cause) {
      fail(messageOf(cause));
    }
    wait(false);
  }
  const line = (key: string, text: ComponentChildren, actions: ComponentChildren, may = true) =>
    gone.includes(key) && may ? [] : [(
      <div class="home-ask" key={key}>
        <p>{text}</p>
        <div>{actions}{may && <Button variant="ghost" onClick={() => hide(key)}>{t('pages.reminders.hide')}</Button>}</div>
      </div>
    )];
  const lists = value.lists.filter(({ slug }) => list === undefined || slug === list).flatMap((one) =>
    line(`menu:${one.id}`, t('pages.reminders.not_in_menu', { list: one.title }),
      <Button disabled={busy} onClick={() => void toMenu(one)}>{busy ? t('pages.start.busy') : t('pages.reminders.to_menu')}</Button>));
  const { ours, around } = value;
  const rows = list !== undefined ? lists : [
    ...value.links.flatMap(({ page, on, says, prices }) => line(`link:${page.id}`,
      <>{t('pages.reminders.not_online', { page: nameOf(page) })} {says ? t('pages.reminders.button', { says, on: nameOf(on) }) : t('pages.reminders.link', { on: nameOf(on) })}</>,
      <a class="g-button" href={editUrl(page)}>{prices ? t('pages.start.own_prices') : t('pages.reminders.open')}</a>, false)),
    ...lists,
    ...(ours.length ? line('ours', t('pages.reminders.ours', { list: listed(ours.map(amount)) }),
      <a class="g-button" href={editUrl(ours[0].page)}>{t('pages.start.read')}</a>) : []),
    ...(can('manageAppearance') ? around : []).flatMap((one) => line(`around:${one.text}`, t('pages.start.every_page', { text: one.text }),
      <a class="g-button" href={placeUrl(one)} onClick={follow}>{t('pages.start.change')}</a>)),
  ];
  if (!rows.length) return null;
  return (
    <section class={list === undefined ? 'home-asks' : 'home-asks home-asks--line'} aria-labelledby="reminders">
      <h2 id="reminders" class={list === undefined ? undefined : 'sr-only'}>{t('pages.reminders.title')}</h2>
      {rows}
      {error && <Problem>{error} <a href={tabUrl('Navigation')} onClick={follow}>{t('publish.problems.menu')}</a></Problem>}
    </section>
  );
}
