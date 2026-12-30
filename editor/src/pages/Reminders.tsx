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
import type { Data } from './Appearance';
import { withApproval } from './approvals';
import { tabUrl } from './settingsTabs';
import { listed, placeUrl, stillMadeUp, type Left } from './startLogic';
import './home.css';
import { t } from '../words';
import { LANGUAGE } from '../words/speak';

interface Named {
  id: string;
  title: string;
  /** Null for a shared part, empty for the home page. */
  slug: string | null;
  /** What its language is called, on a site with several. */
  language?: string;
}
export interface Open {
  links: { page: Named; on: Named; says: string; prices: boolean }[];
  /** Pages of the menu that are not online. Visitors do not see these entries. */
  menu: { page: Named; prices: boolean }[];
  /** `facts` are details that somebody made up, such as a phone number. */
  ours: { page: Named; facts: Left[]; texts: number; pictures: number }[];
  around: Left[];
  lists: Named[];
  /** Content types of which visitors find an empty list, although there is something. */
  empty?: { id: string; name: string; count: number }[];
  /** Nobody has said in which language the site is, so it tells browsers that it is in English. */
  noLanguage?: boolean;
}

/** Lines that somebody does not want to read again. A button that leads nowhere and a number that nobody answers are not among them. */
const HIDDEN = 'gesso.reminders-hidden';
const hidden = (): string[] => [stored(HIDDEN) ?? []].flat() as string[];

const editUrl = ({ id }: Named) => `?page=${encodeURIComponent(id)}`;
const nameOf = ({ title, slug, language }: Named) => (title || (slug === '' ? t('pages.start.the_home') : `/${slug ?? ''}`)) + (language ? ` (${language})` : '');

/** "12 texts and 4 pictures on “Home”" */
const on = (page: Named, left: Pick<Left, 'what'>[]) => t('pages.reminders.on', { list: stillMadeUp(left), page: nameOf(page) });
const amount = ({ page, texts, pictures }: Open['ours'][number]) => on(page, [...Array(texts).fill({ what: 'text' }), ...Array(pictures).fill({ what: 'picture' })]);
/** Somebody can have the same price or the same hours as the example. Nobody has its number. */
const canBeTrue = ({ what }: Pick<Left, 'what'>) => what === 'price' || what === 'hours';
const trueKey = (page: Named, { what, text }: Left) => `true:${page.id}:${what}:${text}`;
const isWord = ({ what }: Left) => what === 'text' || what === 'claim' || what === 'picture';

/** `list`: only whether visitors find this one, for the screen of its posts. */
export function Reminders({ siteId, list }: { siteId: string; list?: string }) {
  const { value, set } = useLoaded((signal) => request<Open>(`/sites/${encodeURIComponent(siteId)}/reminders`, { signal }), [siteId]);
  const [gone, go] = useState(hidden);
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  if (!value) return null;
  const hide = (keys: string[]) => {
    const next = [...hidden().filter((old) => !keys.includes(old)), ...keys].slice(-100);
    store(HIDDEN, next);
    go(next);
  };
  async function toMenu({ id, title, slug }: Named) {
    if (busy) return;
    wait(true);
    fail('');
    try {
      const path = `/sites/${encodeURIComponent(siteId)}/menu`;
      const { offline: _, ...look } = await request<Data & { offline?: unknown }>(`/sites/${encodeURIComponent(siteId)}/appearance`);
      const { revision } = look;
      const links = [...look.links, { label: title.slice(0, 60), href: `/${slug}/` }];
      const saved = await withApproval('publish', { siteId, kind: 'appearance.update', change: { ...look, links } }, (headers) =>
        request(path, { method: 'PUT', headers, body: { revision, links } }));
      if (saved) {
        set({ ...value!, lists: value!.lists.filter((one) => one.id !== id) });
        announce(t('pages.reminders.in_menu', { list: title }));
      }
    } catch (cause) {
      fail(messageOf(cause));
    }
    wait(false);
  }
  const line = (key: string, text: ComponentChildren, actions: ComponentChildren, may = true, right?: string[]) =>
    gone.includes(key) && may ? [] : [(
      <div class="home-ask" key={key}>
        <p>{text}</p>
        <div>{actions}{right ? <Button variant="ghost" onClick={() => hide(right)}>{t('pages.reminders.right')}</Button>
          : may && <Button variant="ghost" onClick={() => hide([key])}>{t('pages.reminders.hide')}</Button>}</div>
      </div>
    )];
  const lists = value.lists.filter(({ slug }) => list === undefined || slug === list).flatMap((one) =>
    line(`menu:${one.id}`, t('pages.reminders.not_in_menu', { list: one.title }),
      <Button disabled={busy} onClick={() => void toMenu(one)}>{busy ? t('pages.start.busy') : t('pages.reminders.to_menu')}</Button>));
  const { around } = value;
  const some = (keep: (fact: Left, page: Named) => boolean) =>
    value.ours.map(({ page, facts }) => ({ page, facts: facts.filter((fact) => keep(fact, page)) })).filter(({ facts }) => facts.length);
  const madeUp = some((fact) => !canBeTrue(fact));
  const maybe = some((fact, page) => canBeTrue(fact) && !gone.includes(trueKey(page, fact)));
  const ours = value.ours.filter(({ texts, pictures }) => texts + pictures);
  const open = (page: Named, prices: boolean) => <a class="g-button" href={editUrl(page)}>{prices ? t('pages.start.own_prices') : t('pages.reminders.open')}</a>;
  const rows = list !== undefined ? lists : [
    ...(LANGUAGE !== 'en' && value.noLanguage && can('manageSettings') ? line('language', t('pages.reminders.language'),
      <a class="g-button" href={tabUrl('Site settings')} onClick={follow}>{t('pages.reminders.choose_language')}</a>) : []),
    ...value.links.flatMap(({ page, on, says, prices }) => line(`link:${page.id}`,
      <>{t('pages.reminders.not_online', { page: nameOf(page) })} {says ? t('pages.reminders.button', { says, on: nameOf(on) }) : t('pages.reminders.link', { on: nameOf(on) })}</>,
      open(page, prices), false)),
    ...value.menu.flatMap(({ page, prices }) => line(`waits:${page.id}`,
      <>{t('pages.reminders.not_online', { page: nameOf(page) })} {t('pages.reminders.menu_waits')}</>, open(page, prices))),
    ...(value.empty ?? []).flatMap(({ id, name, count }) => line(`empty:${id}`, t('pages.reminders.empty', { count, name }),
      <a class="g-button" href={'?collection=' + encodeURIComponent(id)} onClick={follow}>{t('pages.reminders.open')}</a>)),
    ...(madeUp.length ? line('made-up', t('pages.reminders.made_up', { list: listed(madeUp.map(({ page, facts }) => on(page, facts))) }),
      <a class="g-button" href={placeUrl(madeUp[0].facts[0])}>{t('pages.reminders.own')}</a>, false) : []),
    ...(maybe.length ? line('maybe', t('pages.reminders.same', { list: listed(maybe.map(({ page, facts }) => on(page, facts))) }),
      <a class="g-button" href={placeUrl(maybe[0].facts[0])}>{t('pages.reminders.own')}</a>, true,
      maybe.flatMap(({ page, facts }) => facts.map((fact) => trueKey(page, fact)))) : []),
    ...lists,
    ...(ours.length ? line('ours', t('pages.reminders.ours', { list: listed(ours.map(amount)) }),
      <a class="g-button" href={editUrl(ours[0].page)}>{t('pages.start.read')}</a>) : []),
    ...(can('manageAppearance') ? around : []).flatMap((one) => line(`around:${one.text}`, t('pages.start.every_page', { text: one.text }),
      <a class="g-button" href={placeUrl(one)} onClick={follow}>{t('pages.start.change')}</a>, isWord(one))),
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
