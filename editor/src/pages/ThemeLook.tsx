import { useEffect, useState } from 'preact/hooks';
import fonts from '../../../crates/gesso-render/src/theme-fonts.json';
import { messageOf, request } from '../api/request';
import { Button, Input, Select } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import type { Node } from '../state/types';
import type { Data, Theme } from './Appearance';
import { contrast, palette, READABLE } from './themeColors';
import { t } from '../words';

/** What a site without a theme starts from. */
export const plainTheme = (current: boolean): Theme => ({
  font: 'system',
  ink: '#18181b',
  paper: '#ffffff',
  spacing: current ? 0 : 24,
});

const COLORS = [
  ['ink', t('pages.ThemeLook.text_color')],
  ['paper', t('pages.ThemeLook.paper_color')],
  ['accent', t('pages.ThemeLook.buttons_and_links')],
] as const;

type Page = { id: string; title: string; slug: string | null; font: boolean; colors: boolean };
type Overrides = { pages: Page[]; home?: Theme };

/** `Home, Work and 3 more`. */
export function names(pages: { title: string }[]): string {
  const titles = pages.slice(0, 5).map((page) => page.title);
  const more = pages.length - titles.length;
  const last = more ? t('pages.ThemeLook.more', { more }) : titles.pop();
  return titles.length ? t('pages.ThemeLook.and', { titles: titles.join(', '), last }) : (last ?? '');
}

const count = (n: number) => (n === 1 ? t('pages.ThemeLook.1_page') : t('pages.ThemeLook.pages', { n }));

/** Said when text is hard to read on the paper color. */
export function contrastNote(theme: Theme): string {
  const found = contrast(theme.ink, theme.paper);
  if (found === null || found >= READABLE) return '';
  return t('pages.ThemeLook.text_is_hard_to_read', { found: found.toFixed(1), READABLE });
}

/** Of the pages that follow the theme since now, where a text with a color of its own is lost on it. */
async function lostTexts(siteId: string, pages: Page[], theme: Theme | null): Promise<string[]> {
  const url = './readable.js';
  const { readingNoteOf }: typeof import('./readable') =
    import.meta.env.DEV ? await import('./readable') : await import(/* @vite-ignore */ url);
  const design = await request<import('./readable').SiteDesign>(`/sites/${encodeURIComponent(siteId)}/design`).catch(() => null);
  const said: string[] = [];
  for (const { id, title } of pages.slice(0, 50)) {
    const page = await request<{ root: Node }>('/pages/' + encodeURIComponent(id)).catch(() => null);
    const note = page && readingNoteOf(page.root, theme, design);
    if (note) said.push(t('pages.ThemeLook.on', { title, note }));
  }
  return said;
}

/** Pages that set their own font or colors, and the way to make them follow the theme. */
function PageOverrides({ siteId, theme, saved, onUse }: {
  siteId: string;
  theme: Theme | null;
  saved: boolean;
  onUse?: (theme: Theme) => void;
}) {
  const [found, setFound] = useState<Overrides>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [done, setDone] = useState(0);
  const [lost, setLost] = useState<string[]>([]);
  const path = `/sites/${encodeURIComponent(siteId)}/appearance/overrides`;
  useEffect(() => {
    const c = new AbortController();
    request<Overrides>(path, { signal: c.signal })
      .then(setFound)
      .catch(() => c.signal.aborted || setError(t('pages.ThemeLook.could_not_check_which_pages')));
    return () => c.abort();
  }, [path, saved]);
  const pages = found?.pages ?? [];
  async function follow() {
    setBusy(true);
    setError('');
    setLost([]);
    try {
      const body = { pages: pages.slice(0, 500).map((page) => page.id) };
      const reply = await request<{ changed: number; pages: Page[] }>(path, { method: 'POST', body });
      setDone(reply.changed);
      setFound({ ...found, pages: reply.pages });
      // The pages follow the theme already. This only says where to look again.
      setLost(await lostTexts(siteId, pages, theme).catch(() => []));
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  }
  const all = pages.every((page) => page.font && page.colors);
  const what = all ? t('pages.ThemeLook.font_and_colors') : pages.some((page) => page.colors) ? t('pages.ThemeLook.font_or_colors') : 'font';
  return (
    <div aria-live="polite">
      {error && <p role="alert">{error}</p>}
      {done > 0 && (
        <p class="ap-note">
          {t('pages.ThemeLook.now_the_theme_publish_to_2', { done: count(done), value: done === 1 ? t('pages.ThemeLook.follows') : t('pages.ThemeLook.follow'), value2: done === 1 ? t('pages.ThemeLook.it') : t('pages.ThemeLook.them') })}
        </p>
      )}
      {lost.length > 0 && (
        <div class="ap-note">
          <strong>{t('pages.ThemeLook.some_texts_keep_a_color')}</strong>
          {lost.map((line) => (
            <p class="ap-low">{line}</p>
          ))}
          <small>{t('pages.ThemeLook.open_the_page_and_change')}</small>
        </div>
      )}
      {pages.length > 0 && (
        <div class="ap-note">
          <strong>
            {t('pages.ThemeLook.not_follow_the_theme', { count: count(pages.length), value: pages.length === 1 ? t('pages.ThemeLook.does') : t('pages.ThemeLook.do') })}
          </strong>
          <p>
            {t('pages.ThemeLook.own_so_changes_here_do', { pages: names(pages), value: pages.length === 1 ? t('pages.ThemeLook.has_its') : t('pages.ThemeLook.have_their'), what })}
          </p>
          {onUse && found?.home && (
            <Button onClick={() => onUse(found.home!)}>{t('pages.ThemeLook.start_from_the_look_of')}</Button>
          )}
          <Button disabled={busy || !saved} onClick={follow}>
            {busy ? t('pages.ThemeLook.changing_pages') : t('pages.ThemeLook.use_the_theme_on', { count: count(pages.length) })}
          </Button>
          <small>
            {saved
              ? t('pages.ThemeLook.gesso_saves_a_version_of')
              : t('pages.ThemeLook.save_a_theme_first')}
          </small>
        </div>
      )}
    </div>
  );
}

export function ThemeLook({ siteId, draft, dirty, current, change, errors }: {
  siteId: string;
  draft: Data;
  dirty: boolean;
  /** The site has a header drawn from the theme. */
  current: boolean;
  change: (draft: Data) => void;
  errors: FieldErrors;
}) {
  const theme = draft.theme ?? plainTheme(current);
  const set = (part: Partial<Theme>) => change({ ...draft, theme: { ...theme, ...part } });
  const colors = palette(theme);
  const font = fonts.find((f) => f.id === theme.font)?.stack;
  const low = contrastNote(theme);
  return (
    <>
      <h1>{t('pages.settingsTabs.themes')}</h1>
      <p>{t('pages.look.themeHint')}</p>
      <PageOverrides
        siteId={siteId}
        theme={draft.theme}
        saved={!dirty && !!(draft.theme || draft.webfont_family)}
        onUse={draft.theme ? undefined : (home) => change({ ...draft, theme: { ...home, spacing: theme.spacing } })}
      />
      <div class="ap-theme">
        <div>
          <label>
            <span>{t('pages.ThemeLook.font')}</span>
            <Select value={theme.font} onChange={(e) => set({ font: e.currentTarget.value })}>
              {fonts.map((f) => (
                <option value={f.id}>{f.label}</option>
              ))}
            </Select>
          </label>
          {draft.webfont_family && <small>{t('pages.ThemeLook.the_web_font_below_replaces')}</small>}
          {COLORS.map(([key, label]) => (
            <label>
              <span>{label}</span>
              <Input type="color" value={theme[key] ?? theme.ink} onInput={(e) => set({ [key]: e.currentTarget.value })} />
              <Input
                aria-label={t('pages.ThemeLook.hex_value', { label })}
                value={theme[key] ?? ''}
                maxLength={7}
                placeholder={key === 'accent' ? t('pages.ThemeLook.same_as_text') : ''}
                onInput={(e) => set({ [key]: e.currentTarget.value.trim() || (key === 'accent' ? undefined : '') })}
                {...errors.at(`theme.${key}`)}
              />
              {errors.note(`theme.${key}`)}
            </label>
          ))}
          <label>
            <span>{t('pages.ThemeLook.space_around_pages')}</span>
            <Input
              type="range"
              min="0"
              max="96"
              value={theme.spacing}
              onInput={(e) => set({ spacing: Number(e.currentTarget.value) })}
            />
            <output>{t('pages.ThemeLook.px', { spacing: theme.spacing })}</output>
          </label>
          {low && <p role="status" class="ap-low">{low}</p>}
        </div>
        <article class="ap-sample" style={{ color: theme.ink, background: theme.paper, fontFamily: font }}>
          <strong>{t('pages.ThemeLook.sample_heading')}</strong>
          <p>{t('pages.ThemeLook.your_text_looks_like_this', { span: <span style={{ color: colors.link, textDecoration: 'underline' }}>{t('pages.ThemeLook.a_link')}</span> })}</p>
          <p style={{ color: colors.muted }}>{t('pages.ThemeLook.smaller_notes_are_a_little')}</p>
          <span class="ap-button" style={{ color: colors['on-accent'], background: colors.accent }}>{t('pages.ThemeLook.a_button')}</span>
        </article>
      </div>
      <Button onClick={() => change({ ...draft, theme: current ? plainTheme(true) : null })}>{t('pages.ThemeLook.reset_theme')}</Button>
    </>
  );
}
