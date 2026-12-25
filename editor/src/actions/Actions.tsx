/**
 * What can be done with the page and its blocks: by a key, from the menu of a block, or by its name in
 * the command palette. Loaded as assets/actions.js with the first of them.
 */
import { Fragment } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { Craft } from '../canvas/stage';
import type { Command } from '../collections/commands';
import type { Anchor } from '../panels/design/anchor';
import { styleOps } from '../panels/design/apply';
import { allSides, atDevice, oneSide, type Write } from '../panels/design/breakpoints';
import { Popover } from '../panels/design/Popover';
import type { GessoHost } from '../state';
import { can } from '../state/role';
import { shownNode } from '../state/store';
import { Close } from '../ui/controls';
import { keysText } from './keys';
import { ACTIONS, fitting, forKeys, GROUPS, MOVES, nameOf, nowOf, zoomBy, type Action, type Group, type Now, type Tools } from './list';
import './actions.css';
import { t } from '../words';

export type { Tools } from './list';

/** Do what these keys stand for. Without an answer to them now, say so instead of doing nothing. */
export function press(host: GessoHost, tools: Tools, keys: string): void {
  const now = nowOf(host, tools);
  if (!now) return;
  const action = forKeys(keys, now);
  if (action) return action.run(now);
  const wanted = ACTIONS.find((each) => each.keys?.includes(keys));
  if (wanted) tools.tell(t('actions.Actions.does_not_fit_here_select', { what: nameOf(wanted, now) }));
}

export function run(host: GessoHost, tools: Tools, id: string): void {
  const now = nowOf(host, tools);
  const action = now && fitting(now).find((each) => each.id === id);
  if (action) action.run(now);
}

/** Everything that fits now, for the command palette. What is about the chosen block comes first. */
export function commandsOf(host: GessoHost, tools: Tools): Command[] {
  const now = nowOf(host, tools);
  if (!now) return [];
  const block = (action: Action) => Number(!!now.one && !['view', 'page'].includes(action.group));
  return fitting(now)
    .filter(({ id }) => id !== 'palette')
    .sort((a, b) => block(b) - block(a))
    .map((action) => ({
      id: 'here:' + action.id, kind: 'here', name: nameOf(action, now), words: `${action.words ?? ''} ${GROUPS[action.group]}`, note: action.keys && keysText(action.keys[0]!),
      // Chosen again when it runs: the page may be another one by then.
      run: () => run(host, tools, action.id),
    }));
}

const inGroups = <T extends { group: Group }>(all: T[]) =>
  (Object.keys(GROUPS) as Group[]).map((group) => ({ group, list: all.filter((each) => each.group === group) })).filter(({ list }) => list.length);

/** The menu of the chosen blocks, or what one button of their bar offers. */
export function Menu({ host, tools, anchor, part: first, close }: { host: GessoHost; tools: Tools; anchor: Anchor; part?: 'turn' | 'align'; close: () => void }) {
  const [part, open] = useState(first);
  const list = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const all = list.current!;
    all.querySelector<HTMLElement>('[aria-checked=true], .bind-option')?.focus();
  }, [part]);
  const now = nowOf(host, tools);
  if (!now) return null;
  const all = fitting(now);
  const option = (action: Action, role: 'menuitem' | 'menuitemradio' = 'menuitem') => (
    <button type="button" class="bind-option" role={role} key={action.id} aria-checked={role === 'menuitemradio' ? !!action.on?.(now) : undefined}
      onClick={() => {
        close();
        tools.focus();
        action.run(now);
      }}>
      {nameOf(action, now)}
      {action.keys && <kbd>{keysText(action.keys[0]!)}</kbd>}
    </button>
  );
  const more = (which: 'turn' | 'align', name: string) =>
    all.some((each) => each.part === which) && <button type="button" class="bind-option" role="menuitem" aria-haspopup="menu" key={which} onClick={() => open(which)}>{name}<span aria-hidden="true">›</span></button>;
  const label = part === 'turn' ? t('actions.Actions.turn_it_into') : part === 'align' ? t('actions.Actions.where_the_text_stands') : now.places.length > 1 ? t('actions.Actions.what_to_do_with_these') : t('actions.Actions.what_to_do_with_this');
  return (
    <Popover label={label} anchor={anchor} filled close={close}>
      <div class="bind-list act-menu" role="menu" aria-label={label} ref={list}>
        {part
          ? all.filter((each) => each.part === part).map((action) => option(action, 'menuitemradio'))
          : inGroups(all.filter(({ menu }) => menu)).map(({ group, list: some }) => (
              <Fragment key={group}>
                {some.map((action) => option(action))}
                {group === 'look' && <>{more('turn', t('actions.Actions.turn_it_into'))}{more('align', t('actions.Actions.where_the_text_stands'))}</>}
                <hr />
              </Fragment>
            ))}
      </div>
    </Popover>
  );
}

/** Every key, in one place. */
export function Keys({ host, tools, close }: { host: GessoHost; tools: Tools; close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    el.showModal();
    return () => el.close();
  }, []);
  const now = nowOf(host, tools);
  if (!now) return null;
  const shown = [...ACTIONS.filter((action) => action.keys && (!action.build || can('design'))), ...MOVES] as (Action & { keys: string[] })[];
  return (
    <dialog ref={dialog} class="keys-sheet" aria-label={t('actions.Actions.keys')} onClose={close} onClick={(e) => e.target === dialog.current && dialog.current?.close()}>
      <header>
        <h2>{t('actions.Actions.keys')}</h2>
        <Close label={t('actions.Actions.close_the_keys')} onClick={() => dialog.current?.close()} />
      </header>
      <p>{t('actions.Actions.they_work_on_the_page')}{can('design') && ' ' + t('actions.Actions.those_with_a_dot_are')}</p>
      <div class="keys-groups">
        {inGroups(shown).map(({ group, list }) => (
          <section key={group}>
            <h3>{GROUPS[group]}</h3>
            <dl>
              {list.map((action) => (
                <div key={action.id ?? action.keys[0]} class={action.build ? 'is-build' : undefined}>
                  <dt>{action.id === 'write' ? t('actions.Actions.write_or_go_into_it') : nameOf(action, now)}{action.build && <span class="sr-only">{t('actions.Actions.in_build')}</span>}</dt>
                  <dd>{action.keys.map((keys) => <kbd key={keys}>{keysText(keys)}</kbd>)}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </dialog>
  );
}

/** What the tools of craft.ts did with the pointer or the arrow keys. */
export function craft(host: GessoHost, tools: Tools, asked: Craft): void {
  const { store } = host;
  if (asked.what === 'also') {
    const [first, ...rest] = asked.ids;
    if (!first) return;
    store.select(first);
    store.set({ also: rest });
    if (rest.length) tools.say(t('actions.list.chosen', { count: rest.length + 1 }));
  } else if (asked.what === 'zoom') {
    zoomBy(host, asked.by);
  } else if (asked.what === 'style') {
    const node = shownNode(store.getState(), asked.id);
    if (!node || !can('design')) return;
    const at = atDevice(store.getState().device);
    let shown = node;
    const ops = asked.writes.flatMap(({ prop, value }) => {
      const [box, side] = prop.split('-') as ['padding' | 'margin', 'top'];
      const writes: Write[] =
        box !== 'padding' && box !== 'margin' ? [{ prop: `${at}${prop}` as Write['prop'], value }] : side ? oneSide(shown, at, box, side, value) : allSides(at, box, value);
      const some = styleOps(shown, writes, host.isCssValue);
      // Two sides of one box: the second starts from what the first left.
      shown = { ...shown, style: some.reduce((style, op) => (op.op === 'set_style' ? { ...style, [op.prop]: op.value } : op.op === 'unset_style' ? Object.fromEntries(Object.entries(style ?? {}).filter(([key]) => key !== op.prop)) : style), shown.style) } as typeof node;
      return some;
    });
    if (ops.length) store.apply(ops);
  }
}

export type { Now };
