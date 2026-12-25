import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import fonts from '../../../crates/gesso-render/src/theme-fonts.json';
import { messageOf } from '../api/message';
import { RequestError } from '../api/request';
import type { Data, Theme } from '../pages/Appearance';
import { PageOverrides, plainTheme } from './PageOverrides';
import { Button, Input, Select } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import { TabList } from '../ui/kit';
import { LookPreview } from './LookPreview';
import { called } from './called';
import { names, PICKED, startOf, stored, styles, variables } from './merge';
import { idFor, withOne, type Family, type Group, type Named, type Names, type Own, type Weak } from './names';
import { tryLook } from './shown';
import { StyleEditor } from './StyleEditor';
import './look.css';
import { Problem } from '../ui/loaded';
import { t } from '../words';

type View = 'colours' | 'sizes' | 'text' | 'buttons' | 'more';
const VIEWS: { id: View; label: string }[] = [
  { id: 'colours', label: t('look.Look.colours_and_font') },
  { id: 'sizes', label: t('look.Look.sizes_and_spaces') },
  { id: 'text', label: t('look.Look.text_styles') },
  { id: 'buttons', label: t('look.Look.buttons') },
  { id: 'more', label: t('look.Look.icon_and_web_font') },
];
/** Which view a warning is about. */
const VIEW_OF: Record<Weak['group'], View> = { colors: 'colours', text: 'text', buttons: 'buttons' };
const TRY_MS = 250;
const MAX_NAMES = 40;

/** The names and styles a draft has: those it changes, or those that are stored. */
export const ownOf = (draft: Data): Own => draft.own ?? draft.design ?? {};

type Tried = { design?: Names; canvas?: Record<string, unknown>; problem: string };

/** What a draft comes to, worked out by the server without storing it. */
function useTrial(siteId: string, draft: Data, page: string | undefined, may: boolean): Tried {
  const [tried, set] = useState<Tried>({ problem: '' });
  useEffect(() => {
    if (!may || !draft.links) return;
    const c = new AbortController();
    const wait = setTimeout(() => {
      tryLook(siteId, draft, page, c.signal).then(
        (found) => set({ ...found, problem: '' }),
        (cause) => {
          if (c.signal.aborted) return;
          // Half a colour is not worth a word yet, and publishing says itself when somebody else signed in.
          const quiet = cause instanceof RequestError && (cause.status === 400 || cause.status === 401 || (cause.status === 409 && cause.code !== 'in_use'));
          set((old) => ({ ...old, problem: quiet ? '' : messageOf(cause) }));
        },
      );
    }, TRY_MS);
    return () => (clearTimeout(wait), c.abort());
  }, [siteId, draft, page, may]);
  return tried;
}

/** The colours, font, sizes and styles of the whole site, beside a page that shows them. */
export function Look({ siteId, draft, dirty, offline, current, may, designer, change, errors, children }: {
  siteId: string;
  draft: Data;
  dirty: boolean;
  /** Nobody sees the site yet. */
  offline: boolean;
  /** The site has a header drawn from the theme. */
  current: boolean;
  /** This person may change it now. */
  may: boolean;
  designer: boolean;
  change: (draft: Data) => void;
  errors: FieldErrors;
  /** The last view. */
  children: ComponentChildren;
}) {
  const [view, open] = useState<View>(() => VIEWS.find(({ id }) => '#' + id === location.hash)?.id ?? 'colours');
  const [page, choose] = useState<string>();
  const theme = draft.theme ?? plainTheme(current);
  const own = ownOf(draft);
  const tried = useTrial(siteId, draft, page, designer);
  const all = useMemo(() => ({
    colors: names(own, 'colors', theme), type: names(own, 'type', theme), space: names(own, 'space', theme), radius: names(own, 'radius', theme),
  }), [draft]);
  const vars = useMemo(() => variables(own, theme), [draft]);
  const setTheme = (part: Partial<Theme>) => change({ ...draft, theme: { ...theme, ...part } });
  const setOwn = (next: Own) => change({ ...draft, own: next });
  const weak = tried.design?.warnings ?? [];
  const shared = { own, names: all, weak, change: setOwn };
  const tabs = VIEWS.map((one) => {
    const count = weak.filter(({ group }) => VIEW_OF[group] === one.id).length;
    return count ? { ...one, label: `${one.label} (${count})` } : one;
  });
  return (
    <section class="look">
      <PageOverrides
        siteId={siteId}
        theme={draft.theme}
        saved={!dirty && !!(draft.theme || draft.webfont_family)}
        onUse={draft.theme ? undefined : (home) => change({ ...draft, theme: { ...home, spacing: theme.spacing } })}
      />
      <div class="look-panes">
        <div>
          <TabList label={t('look.Look.parts_of_the_look')} tabs={tabs} open={view} onOpen={open}>
            <fieldset disabled={!may}>
              {view === 'colours' && <Colours {...shared} theme={theme} setTheme={setTheme} errors={errors} webfont={!!draft.webfont_family}
                reset={() => change({ ...draft, theme: current ? plainTheme(true) : null })} />}
              {view === 'sizes' && <>
                <NameList {...shared} group="type" title={t('look.Look.text_sizes')} add={t('look.Look.add_a_text_size')} start="19px" />
                <NameList {...shared} group="space" title={t('look.Look.spaces')} add={t('look.Look.add_a_space')} start="32px" />
                <label class="look-around">
                  <span>{t('look.Look.space_around_pages')}</span>
                  <Input type="range" min="0" max="96" value={theme.spacing} onInput={(e) => setTheme({ spacing: Number(e.currentTarget.value) })} />
                  <output>{t('look.Look.px', { spacing: theme.spacing })}</output>
                </label>
                <NameList {...shared} group="radius" title={t('look.Look.corners')} add={t('look.Look.add_a_corner')} start="12px" />
              </>}
              {(view === 'text' || view === 'buttons') && <StyleList key={view} {...shared} family={view} vars={vars} font={fonts.find((f) => f.id === theme.font)?.stack} />}
              {view === 'more' && children}
            </fieldset>
          </TabList>
          {tried.problem && <Problem>{tried.problem}</Problem>}
        </div>
        <LookPreview page={page} choose={choose} canvas={tried.canvas} tries={designer} changed={dirty} offline={offline} />
      </div>
    </section>
  );
}

type Shared = {
  own: Own;
  names: Record<Group, Named[]>;
  weak: Weak[];
  change: (own: Own) => void;
};

/** What is hard to read, and how far off it is. */
function Warning({ weak }: { weak: Weak[] }) {
  return <>
    {weak.map(({ state, behind: under, ratio, needed }) => {
      const behind = under && called(under);
      return <p class="look-weak" key={state} role="status">
        {state === 'hover' ? (behind ? t('look.Look.while_pointed_at_it_is', { behind }) : t('look.Look.while_pointed_at_it_is_2'))
          : state === 'focus' ? (behind ? t('look.Look.with_the_keyboard_focus_it', { behind }) : t('look.Look.with_the_keyboard_focus_it_2'))
          : behind ? t('look.Look.hard_to_read_on', { behind }) : t('look.Look.hard_to_read_on_its_2')}{' '}
        {t('look.Look.its_contrast_is_most_people', { ratio, needed })}
      </p>;
    })}
  </>;
}

function Colours({ theme, setTheme, errors, webfont, reset, ...shared }: Shared & {
  theme: Theme;
  setTheme: (part: Partial<Theme>) => void;
  errors: FieldErrors;
  webfont: boolean;
  reset: () => void;
}) {
  const weakOf = (id: string) => shared.weak.filter((one) => one.group === 'colors' && one.id === id);
  const picked = [
    ['ink', t('look.Look.text'), t('look.Look.text_color')],
    ['paper', t('look.Look.background'), t('look.Look.paper_color')],
    ['accent', t('look.Look.accent'), t('look.Look.buttons_and_links')],
  ] as const;
  return <>
    <label class="look-font">
      <span>{t('look.Look.font')}</span>
      <Select value={theme.font} onChange={(e) => setTheme({ font: e.currentTarget.value })}>
        {/* On a Mac the old one is Courier. */}
        {fonts.filter((f) => f.id !== 'mono' || theme.font === f.id).map((f) => <option key={f.id} value={f.id}>{called(f.label)}</option>)}
      </Select>
      {webfont && <small>{t('look.Look.your_web_font_replaces_this')}</small>}
    </label>
    <h2>{t('look.Look.three_colours_to_choose')}</h2>
    <ul class="look-names">
      {picked.map(([key, name, label]) => (
        <li key={key}>
          <input type="color" aria-label={t('look.Look.swatch', { name })} value={/^#[\da-f]{6}$/i.test(theme[key] ?? '') ? theme[key] : theme.ink} onInput={(e) => setTheme({ [key]: e.currentTarget.value })} />
          <strong>{name}</strong>
          <Input aria-label={t('look.Look.hex_value', { label })} value={theme[key] ?? ''} maxLength={7} placeholder={key === 'accent' ? t('look.Look.same_as_text') : ''}
            onInput={(e) => setTheme({ [key]: e.currentTarget.value.trim() || (key === 'accent' ? undefined : '') })}
            {...errors.at(`theme.${key}`)} />
          {errors.note(`theme.${key}`)}
          <Warning weak={weakOf(key)} />
        </li>
      ))}
    </ul>
    <h2>{t('look.Look.worked_out_from_them')}</h2>
    <p class="look-hint">{t('look.Look.these_follow_the_three_above')}</p>
    <NameList {...shared} group="colors" only="worked" />
    <NameList {...shared} group="colors" only="own" title={t('look.Look.your_colours')} add={t('look.Look.add_a_colour')} start="#c2410c" />
    <Button variant="ghost" onClick={reset}>{t('look.Look.reset_theme')}</Button>
  </>;
}

/** Names of one kind with their values. A name of the site itself can go; one that every site has goes back to its start. */
function NameList({ own, names, weak, change, group, title, add, start = '', only }: Shared & {
  group: Group;
  title?: string;
  add?: string;
  /** What a new one starts from. */
  start?: string;
  only?: 'worked' | 'own';
}) {
  const [adding, setAdding] = useState(false);
  const all = names[group];
  const shown = all.filter(({ id, builtIn }) => (only === 'own' ? !builtIn : only === 'worked' ? builtIn && !PICKED.includes(id) : true));
  const put = ({ id, name }: Named, value: string | undefined) => change(withOne(own, group, id, { id, name: stored(group, id, name), ...(value !== undefined && { value }) }));
  const drop = ({ id }: Named) => change(withOne(own, group, id, null));
  return (
    <div class="look-group">
      {title && <h2>{title}</h2>}
      {only === 'own' && !shown.length && !adding && <p class="look-hint">{t('look.Look.add_the_other_colours_of')}</p>}
      <ul class="look-names">
        {shown.map((one) => (
          <li key={one.id}>
            {group === 'colors'
              ? <input type="color" aria-label={t('look.Look.swatch', { name: one.name })} value={/^#[\da-f]{6}$/i.test(one.value) ? one.value : '#000000'} onInput={(e) => put(one, e.currentTarget.value)} />
              : <Measure group={group} value={one.value} />}
            {one.builtIn ? <strong>{one.name}</strong> : (
              <Input aria-label={t('look.Look.name_of', { name: one.name })} value={one.name} maxLength={40} required
                onChange={(e) => { const name = e.currentTarget.value.trim(); if (name) put({ ...one, name }, one.value); else e.currentTarget.value = one.name; }} />
            )}
            <Input aria-label={t('look.Look.value', { name: one.name })} value={one.value} maxLength={64} spellcheck={false}
              onInput={(e) => put(one, e.currentTarget.value.trim())} />
            {!one.builtIn ? <Button variant="ghost" aria-label={t('look.Look.remove', { name: one.name })} onClick={() => drop(one)}>{t('look.Look.remove_2')}</Button>
              : one.changed && <Button variant="ghost" aria-label={t('look.Look.put_back', { name: one.name })} title={startOf(group, one.id)} onClick={() => drop(one)}>{t('look.Look.put_back_2')}</Button>}
            {group === 'colors' && <Warning weak={weak.filter((w) => w.group === 'colors' && w.id === one.id)} />}
          </li>
        ))}
      </ul>
      {add && (adding
        ? <NewName label={add} close={() => setAdding(false)} make={(name) => {
            const id = idFor(name, all.map((one) => one.id));
            change(withOne(own, group, id, { id, name, value: start }));
            setAdding(false);
          }} />
        : <Button disabled={shown.length >= MAX_NAMES} onClick={() => setAdding(true)}>{add}</Button>)}
    </div>
  );
}

/** A picture of a size, a space or a corner. */
function Measure({ group, value }: { group: Group; value: string }) {
  if (group === 'type') return <span class="look-measure" aria-hidden="true" style={{ fontSize: `min(${value}, 32px)` }}>{t('look.Look.aa')}</span>;
  if (group === 'space') return <span class="look-measure" aria-hidden="true"><i style={{ width: `min(${value}, 100%)` }} /></span>;
  return <span class="look-measure" aria-hidden="true"><b style={{ borderTopLeftRadius: value }} /></span>;
}

function NewName({ label, make, close }: { label: string; make: (name: string) => void; close: () => void }) {
  const [name, type] = useState('');
  const field = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => field.current?.focus(), []);
  const submit = () => name.trim() && make(name.trim());
  return (
    <div class="look-new" role="group" aria-label={label}>
      <Input ref={field} aria-label={t('look.Look.name')} placeholder={t('look.Look.name')} value={name} maxLength={40} onInput={(e) => type(e.currentTarget.value)}
        onKeyDown={(e) => { if (e.key === 'Enter') submit(); if (e.key === 'Escape') close(); }} />
      <Button variant="primary" disabled={!name.trim()} onClick={submit}>{t('look.Look.add')}</Button>
      <Button onClick={close}>{t('look.Look.cancel')}</Button>
    </div>
  );
}

/** Text or button styles. Each shows itself; one at a time is open to change it. */
function StyleList({ own, names, weak, change, family, vars, font }: Shared & { family: Family; vars: Record<string, string>; font?: string }) {
  const [opened, open] = useState('');
  const [adding, setAdding] = useState(false);
  const all = styles(own, family);
  const text = family === 'text';
  return (
    <div class="look-group">
      <p class="look-hint">{text ? t('look.Look.choose_a_style_for_a') : t('look.Look.choose_a_style_for_a_2')}</p>
      <ul class="look-styles">
        {all.map((one) => {
          const isOpen = opened === one.id;
          const put = (part: Partial<typeof one>) => change(withOne(own, family, one.id, { id: one.id, name: stored(family, one.id, one.name), style: one.style, ...part }));
          const plain = Object.fromEntries(Object.entries(one.style).filter(([key]) => !key.includes(':')));
          return (
            <li key={one.id} class={isOpen ? 'is-open' : undefined}>
              <button type="button" class="look-style-name" aria-expanded={isOpen} onClick={() => open(isOpen ? '' : one.id)}>
                <span>{one.name}</span>
                <span class="look-specimen" aria-hidden="true" style={{ ...vars, fontFamily: font, background: 'var(--site-paper)', color: 'var(--site-ink)' }}>
                  <span style={plain}>{text ? t('look.Look.the_quick_brown_fox') : t('look.Look.read_more')}</span>
                </span>
              </button>
              <Warning weak={weak.filter((w) => w.group === family && w.id === one.id)} />
              {isOpen && <>
                {!one.builtIn && (
                  <label class="look-rename"><span>{t('look.Look.name')}</span>
                    <Input value={one.name} maxLength={40} onChange={(e) => { const name = e.currentTarget.value.trim(); if (name) put({ name }); else e.currentTarget.value = one.name; }} />
                  </label>
                )}
                <StyleEditor family={family} look={one} names={names} change={(style) => put({ style })} />
                {(one.changed || !one.builtIn) && (
                  <Button variant="ghost" onClick={() => change(withOne(own, family, one.id, null))}>{one.builtIn ? t('look.Look.put_back_2') : t('look.Look.remove_this_style')}</Button>
                )}
              </>}
            </li>
          );
        })}
      </ul>
      {adding
        ? <NewName label={text ? t('look.Look.add_a_text_style') : t('look.Look.add_a_button_style')} close={() => setAdding(false)} make={(name) => {
            const taken = [...styles(own, 'text'), ...styles(own, 'buttons')].map(({ id }) => id);
            const id = idFor(name, taken);
            // It starts as a copy, so there is something to see.
            const { style } = all.find((one) => one.id === (text ? 'body' : 'main')) ?? all[0];
            change(withOne(own, family, id, { id, name, style }));
            setAdding(false);
            open(id);
          }} />
        : <Button disabled={all.length >= MAX_NAMES} onClick={() => setAdding(true)}>{text ? t('look.Look.add_a_text_style') : t('look.Look.add_a_button_style')}</Button>}
    </div>
  );
}
