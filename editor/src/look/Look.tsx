import type { ComponentChildren } from 'preact';
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'preact/hooks';
import fonts from '../../../crates/gesso-render/src/theme-fonts.json';
import { messageOf } from '../api/message';
import { request, RequestError } from '../api/request';
import type { Data, Theme } from '../pages/Appearance';
import { PageOverrides, plainTheme } from './PageOverrides';
import { Button, Input, Select } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import { TabList } from '../ui/kit';
import { LookPreview } from './LookPreview';
import { called } from './called';
import { fluid, inPixels, readFluid, sizeOf } from './fluid';
import { firstName, names, PICKED, startOf, stored, styles, variables } from './merge';
import { GROUPS, idFor, withOne, type Family, type Group, type Named, type Names, type Own, type OwnName, type Weak } from './names';
import { contrast } from '../pages/themeColors';
import { tryLook } from './shown';
import { loadMore } from '../panels/design/loadMore';
import { StyleEditor } from './StyleEditor';
import './look.css';
import { Problem, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { t } from '../words';

type View = 'colours' | 'sizes' | 'text' | 'buttons' | 'blocks' | 'more';
const VIEWS: { id: View; label: string }[] = [
  { id: 'colours', label: t('look.Look.colours_and_font') },
  { id: 'sizes', label: t('look.Look.sizes_and_spaces') },
  { id: 'text', label: t('look.Look.text_styles') },
  { id: 'buttons', label: t('look.Look.buttons') },
  { id: 'blocks', label: t('look.Look.block_styles') },
  { id: 'more', label: t('look.Look.icon_and_web_font') },
];
/** Which view a warning is about. */
const VIEW_OF: Record<Weak['group'], View> = { colors: 'colours', text: 'text', buttons: 'buttons', classes: 'blocks' };
const FAMILY_OF: Partial<Record<View, Family>> = { text: 'text', buttons: 'buttons', blocks: 'classes' };
const TRY_MS = 250;
const MAX_NAMES = 40;

/** The names and styles a draft has: those it changes, or those that are stored. */
export const ownOf = (draft: Data): Own => draft.own ?? draft.design ?? {};

type Tried = { design?: Names; canvas?: Record<string, unknown>; problem: string };

/** What a draft comes to, worked out by the server without storing it. */
function useTrial(siteId: string, draft: Data, page: string | undefined, may: boolean): Tried {
  const [tried, set] = useState<Tried>({ problem: '' });
  const last = useRef(draft);
  useEffect(() => {
    if (!may || !draft.links) return;
    const c = new AbortController();
    // Only somebody who types is waited for.
    const typing = !page || last.current !== draft;
    last.current = draft;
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
    }, typing ? TRY_MS : 0);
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
  const all = useMemo(() => {
    const every = Object.fromEntries(GROUPS.map((group) => [group, names(own, group, theme)])) as Record<Group, Named[]>;
    // What the server worked out for dark mode, and at once what was chosen.
    const dark = (id: string) => own.colors?.find((one) => one.id === id)?.dark ?? tried.design?.colors.find((one) => one.id === id)?.dark;
    return { ...every, colors: every.colors.map((one) => ({ ...one, dark: dark(one.id) })) };
  }, [draft, tried.design]);
  const vars = useMemo(() => variables(own, theme), [draft]);
  const uses = useLoaded((signal) => request<Uses>(`/sites/${encodeURIComponent(siteId)}/design/uses`, { signal }), [siteId]).value;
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
                <NameList {...shared} group="type" title={t('look.Look.text_sizes')} add={t('look.Look.add_a_text_size')} start="1.1875rem" />
                <NameList {...shared} group="space" title={t('look.Look.spaces')} add={t('look.Look.add_a_space')} start="32px" />
                <label class="look-around">
                  <span>{t('look.Look.space_around_pages')}</span>
                  <Input type="range" min="0" max="96" value={theme.spacing} onInput={(e) => setTheme({ spacing: Number(e.currentTarget.value) })} />
                  <output>{t('look.Look.px', { spacing: theme.spacing })}</output>
                </label>
                <NameList {...shared} group="radius" title={t('look.Look.corners')} add={t('look.Look.add_a_corner')} start="12px" />
                <Further title={t('look.Look.widths_shadows_and_the_like')} open={(['width', 'shadow', 'font', 'weight', 'line'] as const).some((group) => !!own[group]?.length)}>
                  <NameList {...shared} group="width" title={t('look.Look.widths')} add={t('look.Look.add_a_width')} start="720px" />
                  <NameList {...shared} group="shadow" title={t('look.Look.shadows')} add={t('look.Look.add_a_shadow')} start="0 4px 12px rgb(0 0 0 / 15%)" />
                  <NameList {...shared} group="font" title={t('look.Look.fonts')} add={t('look.Look.add_a_font')} start="Georgia, serif" />
                  <NameList {...shared} group="weight" title={t('look.Look.weights')} add={t('look.Look.add_a_weight')} start="600" />
                  <NameList {...shared} group="line" title={t('look.Look.line_heights')} add={t('look.Look.add_a_line_height')} start="1.4" />
                </Further>
              </>}
              {FAMILY_OF[view] && <StyleList key={view} {...shared} uses={uses} siteId={siteId} family={FAMILY_OF[view]} vars={vars} font={fonts.find((f) => f.id === theme.font)?.stack} />}
              {view === 'more' && children}
            </fieldset>
          </TabList>
          {tried.problem && <Problem>{tried.problem}</Problem>}
        </div>
        <LookPreview page={page} choose={choose} canvas={tried.canvas} tries={designer} names={own.dark ? tried.design : undefined} changed={dirty} offline={offline} />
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
    {weak.map(({ state, behind: under, ratio, needed, dark }) => {
      const behind = under && called(under);
      return <p class="look-weak" key={state + dark} role="status">
        {dark && <>{t('look.Look.in_dark_mode')} </>}
        {state && state !== 'hover' && state !== 'focus' ? t('look.Look.at_another_moment_it_is')
          : state === 'hover' ? (behind ? t('look.Look.while_pointed_at_it_is', { behind }) : t('look.Look.while_pointed_at_it_is_2'))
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
    ['ink', t('look.Look.text')],
    ['paper', t('look.Look.background')],
    ['accent', t('look.Look.accent')],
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
      {picked.map(([key, name]) => {
        const one = shared.names.colors.find(({ id }) => id === key)!;
        const shown = one.changed ? one.name : name;
        return (
          <li key={key}>
            <input type="color" aria-label={t('look.Look.swatch', { name: shown })} value={/^#[\da-f]{6}$/i.test(theme[key] ?? '') ? theme[key] : theme.ink} onInput={(e) => setTheme({ [key]: e.currentTarget.value })} />
            <NameOf one={{ ...one, name: shown }} rename={(name) => shared.change(withPart(shared.own, 'colors', one, { name }))} />
            <Input aria-label={t('look.Look.hex_value', { name: shown })} value={theme[key] ?? ''} maxLength={7} placeholder={key === 'accent' ? t('look.Look.same_as_text') : ''}
              onInput={(e) => setTheme({ [key]: e.currentTarget.value.trim() || (key === 'accent' ? undefined : '') })}
              {...errors.at(`theme.${key}`)} />
            <DarkSwatch {...shared} one={{ ...one, name: shown }} />
            {errors.note(`theme.${key}`)}
            <Warning weak={weakOf(key)} />
          </li>
        );
      })}
    </ul>
    <h2>{t('look.Look.worked_out_from_them')}</h2>
    <p class="look-hint">{t('look.Look.these_follow_the_three_above')}</p>
    <NameList {...shared} group="colors" only="worked" />
    <NameList {...shared} group="colors" only="own" title={t('look.Look.your_colours')} add={t('look.Look.add_a_colour')} start="#c2410c" />
    <Further title={t('look.Look.gradients')} open={!!shared.own.gradient?.length}>
      <NameList {...shared} group="gradient" add={t('look.Look.add_a_gradient')} start="linear-gradient(135deg, var(--site-accent), var(--site-ink))" />
    </Further>
    <DarkMode {...shared} theme={theme} />
    <Button variant="ghost" onClick={reset}>{t('look.Look.reset_theme')}</Button>
  </>;
}

/** Something that most sites never need, one click away. */
function Further({ title, open, children }: { title: string; open: boolean; children: ComponentChildren }) {
  const [was] = useState(open);
  return <details class="look-further" open={was}><summary>{title}</summary>{children}</details>;
}

/** What the site stores of a name, with `part` of it changed. Nothing is left when it says what every site has. */
function withPart(own: Own, group: Group, one: Named, part: Partial<OwnName>): Own {
  const next: OwnName = { ...own[group]?.find(({ id }) => id === one.id), id: one.id, ...part, name: stored(group, one.id, part.name ?? one.name) };
  for (const key of ['value', 'dark'] as const) if (next[key] === undefined) delete next[key];
  const plain = one.builtIn && next.value === undefined && next.dark === undefined && next.name === firstName(group, one.id);
  return withOne(own, group, one.id, plain ? null : next);
}

/** The name of a colour or a size, which can be another one. What refers to it keeps doing so. */
function NameOf({ one, rename }: { one: Named; rename: (name: string) => void }) {
  const [renaming, start] = useState(false);
  if (one.builtIn && !renaming)
    return <span class="look-name"><strong>{one.name}</strong><button type="button" class="look-pen" aria-label={t('look.Look.rename', { name: one.name })} title={t('look.Look.rename_2')} onClick={() => start(true)}>
      <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="m3 13 .6-3L11 2.6 13.4 5 6 12.4zM9.6 4 12 6.400" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" /></svg>
    </button></span>;
  return (
    <Input ref={(el) => { if (renaming && el && el.ownerDocument.activeElement === el.ownerDocument.body) el.focus(); }} aria-label={t('look.Look.name_of', { name: one.name })} value={one.name} maxLength={40} required
      onBlur={() => start(false)}
      onChange={(e) => { const name = e.currentTarget.value.trim(); if (name) rename(name); else e.currentTarget.value = one.name; }} />
  );
}

/** What a colour is in dark mode, once the site has one. */
function DarkSwatch({ own, change, one }: Shared & { one: Named }) {
  if (!own.dark) return null;
  const chosen = own.colors?.find(({ id }) => id === one.id)?.dark;
  const put = (dark: string | undefined) => change(withPart(own, 'colors', one, { dark }));
  const shown = one.dark ?? one.value;
  return (
    <span class="look-dark">
      <span>{t('look.Look.in_dark_mode_2')}</span>
      <input type="color" aria-label={t('look.Look.in_dark_mode_swatch', { name: one.name })} value={/^#[\da-f]{6}$/i.test(shown) ? shown : '#000000'} onInput={(e) => put(e.currentTarget.value)} />
      <small>{chosen ? chosen : one.dark ? t('look.Look.worked_out', { value: one.dark }) : t('look.Look.the_same')}</small>
      {chosen && <Button variant="ghost" aria-label={t('look.Look.put_back_in_dark_mode', { name: one.name })} onClick={() => put(undefined)}>{t('look.Look.put_back_2')}</Button>}
    </span>
  );
}

/** Whether visitors get dark colours, and who decides it. */
function DarkMode({ own, change, theme }: Shared & { theme: Theme }) {
  const [ink, paper] = [contrast(theme.ink, '#ffffff'), contrast(theme.paper, '#ffffff')];
  const already = ink !== null && paper !== null && ink < paper;
  return (
    <section class="look-group">
      <h2>{t('look.Look.dark_mode')}</h2>
      <label class="look-font look-whole">
        <span>{t('look.Look.visitors_see_dark_colours')}</span>
        <Select value={own.dark ?? ''} disabled={already && !own.dark} onChange={(e) => {
          const { dark: _, ...rest } = own;
          const dark = e.currentTarget.value as '' | 'device' | 'choice';
          change(dark ? { ...rest, dark } : rest);
        }}>
          <option value="">{t('look.Look.never')}</option>
          <option value="device">{t('look.Look.when_their_device_is_set')}</option>
          <option value="choice">{t('look.Look.when_they_choose_it_or')}</option>
        </Select>
        <small>{already ? t('look.Look.your_colours_are_dark_already')
          : own.dark === 'choice' ? t('look.Look.show_the_switch_in_the')
          : own.dark ? t('look.Look.each_colour_above_now_has') : t('look.Look.gesso_works_out_the_dark')}</small>
      </label>
    </section>
  );
}

type Editors = Pick<typeof import('../panels/design/More'), 'GradientField' | 'ShadowField'>;

/** Names of one kind with their values. A name of the site itself can go; one that every site has goes back to its start. */
function NameList(shared: Shared & {
  group: Group;
  title?: string;
  add?: string;
  /** What a new one starts from. */
  start?: string;
  only?: 'worked' | 'own';
}) {
  const { own, names, weak, change, group, title, add, start = '', only } = shared;
  const [adding, setAdding] = useState(false);
  const [editors, setEditors] = useState<Editors>();
  const [opened, open] = useState('');
  const drawn = group === 'shadow' || group === 'gradient';
  const all = names[group];
  const shown = all.filter(({ id, builtIn }) => (only === 'own' ? !builtIn : only === 'worked' ? builtIn && !PICKED.includes(id) : true));
  const put = (one: Named, part: Partial<OwnName>) => change(withPart(own, group, one, part));
  const drop = ({ id }: Named) => change(withOne(own, group, id, null));
  const Editor = editors && (group === 'shadow' ? editors.ShadowField : editors.GradientField);
  return (
    <div class="look-group">
      {title && <h2>{title}</h2>}
      {only === 'own' && !shown.length && !adding && <p class="look-hint">{t('look.Look.add_the_other_colours_of')}</p>}
      <ul class="look-names">
        {shown.map((one) => (
          <li key={one.id}>
            {group === 'colors'
              ? <input type="color" aria-label={t('look.Look.swatch', { name: one.name })} value={/^#[\da-f]{6}$/i.test(one.value) ? one.value : '#000000'} onInput={(e) => put(one, { value: e.currentTarget.value })} />
              : <Measure group={group} value={one.value} names={names} />}
            <NameOf one={one} rename={(name) => put(one, { name })} />
            {drawn ? <Button aria-expanded={opened === one.id} aria-label={t('look.Look.change', { name: one.name })} onClick={() => {
                open(opened === one.id ? '' : one.id);
                loadMore().then(setEditors, (cause) => announce(messageOf(cause)));
              }}>{t('look.Look.change_2')}</Button>
              : group === 'type' ? <Size one={one} change={(value) => put(one, { value })} />
              : <Input aria-label={t('look.Look.value', { name: one.name })} value={one.value} maxLength={group === 'font' ? 200 : 64} spellcheck={false}
                  onInput={(e) => put(one, { value: e.currentTarget.value.trim() })} />}
            {!one.builtIn ? <Button variant="ghost" aria-label={t('look.Look.remove', { name: one.name })} onClick={() => drop(one)}>{t('look.Look.remove_2')}</Button>
              : one.changed && <Button variant="ghost" aria-label={t('look.Look.put_back', { name: one.name })} title={group === 'type' ? inPixels(startOf(group, one.id) ?? '') : startOf(group, one.id)} onClick={() => drop(one)}>{t('look.Look.put_back_2')}</Button>}
            {Editor && opened === one.id && <div class="look-made d"><Editor label={one.name} colors={names.colors} value={one.value} onChange={(value) => put(one, { value: value === 'none' || !value ? start : value })} /></div>}
            {group === 'colors' && <DarkSwatch {...shared} one={one} />}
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

/** A size of text: one for every screen, or one that grows from a phone to a computer. */
function Size({ one, change }: { one: Named; change: (value: string) => void }) {
  const grows = readFluid(one.value);
  const now = inPixels(one.value);
  const field = (label: string, value: string, set: (value: string) => void) =>
    <Input aria-label={label} title={label} value={value} maxLength={64} spellcheck={false} onInput={(e) => set(e.currentTarget.value.trim())} />;
  const px = (value: string) => Number(/^(\d+(?:\.\d+)?)(?:px)?$/.exec(value)?.[1] ?? 0);
  return (
    <span class="look-size">
      {grows ? <>
        {field(t('look.Look.on_phones', { name: one.name }), `${grows[0]}px`, (v) => px(v) && change(fluid(px(v), grows[1])))}
        {field(t('look.Look.on_computers', { name: one.name }), `${grows[1]}px`, (v) => px(v) && change(fluid(grows[0], px(v))))}
      </> : field(t('look.Look.value', { name: one.name }), now, (v) => change(sizeOf(v)))}
      {(grows || /^\d+(\.\d+)?px$/.test(now)) && (
        <button type="button" class="look-grows" aria-pressed={!!grows} aria-label={t('look.Look.grows_with_the_window', { name: one.name })} title={t('look.Look.grows_from_phones_to_computers')}
          onClick={() => change(grows ? sizeOf(`${grows[1]}px`) : fluid(Math.max(12, Math.round(px(now) * 0.75)), px(now)))}>↔</button>
      )}
    </span>
  );
}

/** What a name of the site looks like. */
function Measure({ group, value, names }: { group: Group; value: string; names: Record<Group, Named[]> }) {
  // A shadow or a gradient can be made of colours of the site.
  const colors = Object.fromEntries(names.colors.map((one) => [one.css.slice(4, -1), one.value]));
  if (group === 'shadow') return <span class="look-measure" aria-hidden="true"><b class="look-card" style={{ ...colors, boxShadow: value }} /></span>;
  if (group === 'gradient') return <span class="look-measure" aria-hidden="true"><b class="look-card" style={{ ...colors, backgroundImage: value }} /></span>;
  if (group === 'font' || group === 'weight') return <span class="look-measure" aria-hidden="true" style={{ fontSize: '22px', [group === 'font' ? 'fontFamily' : 'fontWeight']: value }}>{t('look.Look.aa')}</span>;
  if (group === 'line') return <span class="look-measure is-lines" aria-hidden="true"><i style={{ marginBottom: `calc((${value || 1} - 1) * 12px)` }} /><i /></span>;
  if (group === 'width') return <span class="look-measure" aria-hidden="true"><i style={{ width: `calc(${value} / 24)`, maxWidth: '100%' }} /></span>;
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

/** How many pages use each style, and how many blocks on them, as `GET /sites/{id}/design/uses` answers. */
type Uses = Record<'names' | 'looks' | 'classes' | 'blocks', Record<string, number>>;

/** Where a style is worn, for who wants to know before it changes. */
function UsedOn({ siteId, family, id, count, blocks }: { siteId: string; family: Family; id: string; count: number; blocks: number }) {
  const [places, setPlaces] = useState<{ kind: string; id: string; name: string }[]>();
  const [failed, setFailed] = useState(false);
  if (!count) return <p class="look-hint">{t('look.Look.not_used_yet')}</p>;
  const show = () => {
    setFailed(false);
    request<{ places: NonNullable<typeof places> }>(`/sites/${encodeURIComponent(siteId)}/design/uses?${family === 'classes' ? 'class' : 'look'}=${encodeURIComponent(id)}`).then((found) => setPlaces(found.places), () => setFailed(true));
  };
  return (
    <div class="look-used">
      <span>{/* Without a block in a draft, visitors still see it on the published page. */}
        {blocks ? t('look.Look.blocks_on_pages', { blocks: t('look.Look.blocks', { count: blocks }), pages: t('look.Look.pages', { count }) }) : t('look.Look.only_on_published', { pages: t('look.Look.pages', { count }) })}</span>{' '}
      {!places && <Button variant="ghost" onClick={show}>{t('look.Look.show_where')}</Button>}
      {failed && <Problem>{t('look.Look.could_not_load_where_it')}</Problem>}
      {places && <ul>{places.map((place) => <li key={place.kind + place.id}>{place.name}</li>)}</ul>}
    </div>
  );
}

const ABOUT: Record<Family, { hint: string; add: string }> = {
  text: { hint: t('look.Look.choose_a_style_for_a'), add: t('look.Look.add_a_text_style') },
  buttons: { hint: t('look.Look.choose_a_style_for_a_2'), add: t('look.Look.add_a_button_style') },
  classes: { hint: t('look.Look.every_block_can_wear_one'), add: t('look.Look.add_a_block_style') },
};

/** Styles of one kind. Each shows itself; one at a time is open to change it. */
function StyleList({ own, names, weak, change, family, vars, font, uses, siteId }: Shared & { family: Family; vars: Record<string, string>; font?: string; uses?: Uses; siteId: string }) {
  const [opened, open] = useState('');
  const [adding, setAdding] = useState(false);
  const all = styles(own, family);
  const text = family === 'text';
  const blocks = family === 'classes';
  const about = ABOUT[family];
  return (
    <div class="look-group">
      <p class="look-hint">{about.hint}</p>
      <ul class="look-styles">
        {all.map((one) => {
          const isOpen = opened === one.id;
          const put = (part: Partial<typeof one>) => change(withOne(own, family, one.id, { id: one.id, name: stored(family, one.id, one.name), style: one.style, ...part }));
          // A sample stays in its place.
          const plain = Object.fromEntries(Object.entries(one.style).filter(([key]) => !key.includes(':') && !/^(position|top|right|bottom|left|margin.*|width|height|min-.*|max-.*|transform|transition)$/.test(key)));
          const worn = uses?.blocks[one.id] ?? 0;
          const count = uses && (blocks ? uses.classes : uses.looks)[one.id];
          return (
            <li key={one.id} class={isOpen ? 'is-open' : undefined}>
              <button type="button" class="look-style-name" aria-expanded={isOpen} onClick={() => open(isOpen ? '' : one.id)}>
                <span>{one.name}{!!worn && blocks && <small> {worn}×</small>}</span>
                <span class="look-specimen" aria-hidden="true" style={{ ...vars, fontFamily: font, background: 'var(--site-paper)', color: 'var(--site-ink)' }}>
                  <span style={blocks ? { display: 'block', ...plain } : plain}>{text ? t('look.Look.the_quick_brown_fox') : blocks ? t('look.Look.a_block') : t('look.Look.read_more')}</span>
                </span>
              </button>
              <Warning weak={weak.filter((w) => w.group === family && w.id === one.id)} />
              {isOpen && <>
                <label class="look-rename"><span>{t('look.Look.name')}</span>
                  <Input value={one.name} maxLength={40} onChange={(e) => { const name = e.currentTarget.value.trim(); if (name) put({ name }); else e.currentTarget.value = one.name; }} />
                </label>
                {uses && <UsedOn siteId={siteId} family={family} id={one.id} count={count ?? 0} blocks={worn} />}
                <StyleEditor family={family} look={one} names={names} dark={!!own.dark} change={(style) => put({ style })} />
                {(one.changed || !one.builtIn) && (
                  <Button variant="ghost" onClick={() => change(withOne(own, family, one.id, null))}>{one.builtIn ? t('look.Look.put_back_2') : t('look.Look.remove_this_style')}</Button>
                )}
              </>}
            </li>
          );
        })}
      </ul>
      {adding
        ? <NewName label={about.add} close={() => setAdding(false)} make={(name) => {
            const taken = (['text', 'buttons', 'classes'] as const).flatMap((one) => styles(own, one)).map(({ id }) => id);
            const id = idFor(name, taken);
            // It starts as a copy, so there is something to see.
            const style = blocks ? CARD : (all.find((one) => one.id === (text ? 'body' : 'main')) ?? all[0]!).style;
            change(withOne(own, family, id, { id, name, style }));
            setAdding(false);
            open(id);
          }} />
        : <Button disabled={all.length >= MAX_NAMES} onClick={() => setAdding(true)}>{about.add}</Button>}
    </div>
  );
}

/** What a new block style starts from. */
const CARD = { padding: 'var(--site-space-l)', 'background-color': 'var(--site-surface)', 'border-radius': 'var(--site-radius-m)' };
