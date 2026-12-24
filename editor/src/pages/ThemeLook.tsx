import { useEffect, useState } from 'preact/hooks';
import { lookWords } from '../words/look';
import fonts from '../../../crates/gesso-render/src/theme-fonts.json';
import { messageOf, request } from '../api/request';
import { Button, Input, Select } from '../ui/controls';
import type { FieldErrors } from '../ui/fieldErrors';
import type { Node } from '../state/types';
import type { Data, Theme } from './Appearance';
import { contrast, palette, READABLE } from './themeColors';

/** What a site without a theme starts from. */
export const plainTheme = (current: boolean): Theme => ({
  font: 'system',
  ink: '#18181b',
  paper: '#ffffff',
  spacing: current ? 0 : 24,
});

const COLORS = [
  ['ink', 'Text color'],
  ['paper', 'Paper color'],
  ['accent', 'Buttons and links'],
] as const;

type Page = { id: string; title: string; slug: string | null; font: boolean; colors: boolean };
type Overrides = { pages: Page[]; home?: Theme };

/** `Home, Work and 3 more`. */
export function names(pages: { title: string }[]): string {
  const titles = pages.slice(0, 5).map((page) => page.title);
  const more = pages.length - titles.length;
  const last = more ? `${more} more` : titles.pop();
  return titles.length ? `${titles.join(', ')} and ${last}` : (last ?? '');
}

const count = (n: number) => (n === 1 ? '1 page' : `${n} pages`);

/** Said when text is hard to read on the paper color. */
export function contrastNote(theme: Theme): string {
  const found = contrast(theme.ink, theme.paper);
  if (found === null || found >= READABLE) return '';
  return `Text is hard to read in these colors: contrast ${found.toFixed(1)}:1. Aim for ${READABLE}:1 or more.`;
}

/** Of the pages that follow the theme since now, where a text with a color of its own is lost on it. */
async function lostTexts(pages: Page[], theme: Theme | null): Promise<string[]> {
  const url = './readable.js';
  const { readingNoteOf }: typeof import('./readable') =
    import.meta.env.DEV ? await import('./readable') : await import(/* @vite-ignore */ url);
  const said: string[] = [];
  for (const { id, title } of pages.slice(0, 50)) {
    const page = await request<{ root: Node }>('/pages/' + encodeURIComponent(id)).catch(() => null);
    const note = page && readingNoteOf(page.root, theme);
    if (note) said.push(`On ${title}, ${note}`);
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
      .catch(() => c.signal.aborted || setError('Could not check which pages follow the theme.'));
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
      setLost(await lostTexts(pages, theme).catch(() => []));
    } catch (e) {
      setError(messageOf(e));
    } finally {
      setBusy(false);
    }
  }
  const all = pages.every((page) => page.font && page.colors);
  const what = all ? 'font and colors' : pages.some((page) => page.colors) ? 'font or colors' : 'font';
  return (
    <div aria-live="polite">
      {error && <p role="alert">{error}</p>}
      {done > 0 && (
        <p class="ap-note">
          {count(done)} now {done === 1 ? 'follows' : 'follow'} the theme. Publish {done === 1 ? 'it' : 'them'} to update
          your site. To go back, open the page and choose History.
        </p>
      )}
      {lost.length > 0 && (
        <div class="ap-note">
          <strong>Some texts keep a color of their own</strong>
          {lost.map((line) => (
            <p class="ap-low">{line}</p>
          ))}
          <small>Open the page and change the color in Build → Design. The checklist before publishing names them too.</small>
        </div>
      )}
      {pages.length > 0 && (
        <div class="ap-note">
          <strong>
            {count(pages.length)} {pages.length === 1 ? 'does' : 'do'} not follow the theme
          </strong>
          <p>
            {names(pages)} {pages.length === 1 ? 'has its' : 'have their'} own {what}, so changes here do not show there.
          </p>
          {onUse && found?.home && (
            <Button onClick={() => onUse(found.home!)}>Start from the look of the home page</Button>
          )}
          <Button disabled={busy || !saved} onClick={follow}>
            {busy ? 'Changing pages…' : `Use the theme on ${count(pages.length)}`}
          </Button>
          <small>
            {saved
              ? 'Gesso saves a version of each page first, then changes the drafts. Nothing goes live until you publish.'
              : 'Save a theme first.'}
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
      <h1>Theme</h1>
      <p>{lookWords.themeHint}</p>
      <PageOverrides
        siteId={siteId}
        theme={draft.theme}
        saved={!dirty && !!(draft.theme || draft.webfont_family)}
        onUse={draft.theme ? undefined : (home) => change({ ...draft, theme: { ...home, spacing: theme.spacing } })}
      />
      <div class="ap-theme">
        <div>
          <label>
            <span>Font</span>
            <Select value={theme.font} onChange={(e) => set({ font: e.currentTarget.value })}>
              {fonts.map((f) => (
                <option value={f.id}>{f.label}</option>
              ))}
            </Select>
          </label>
          {draft.webfont_family && <small>The web font below replaces this one.</small>}
          {COLORS.map(([key, label]) => (
            <label>
              <span>{label}</span>
              <Input type="color" value={theme[key] ?? theme.ink} onInput={(e) => set({ [key]: e.currentTarget.value })} />
              <Input
                aria-label={`${label}, hex value`}
                value={theme[key] ?? ''}
                maxLength={7}
                placeholder={key === 'accent' ? 'Same as text' : ''}
                onInput={(e) => set({ [key]: e.currentTarget.value.trim() || (key === 'accent' ? undefined : '') })}
                {...errors.at(`theme.${key}`)}
              />
              {errors.note(`theme.${key}`)}
            </label>
          ))}
          <label>
            <span>Space around pages</span>
            <Input
              type="range"
              min="0"
              max="96"
              value={theme.spacing}
              onInput={(e) => set({ spacing: Number(e.currentTarget.value) })}
            />
            <output>{theme.spacing}px</output>
          </label>
          {low && <p role="status" class="ap-low">{low}</p>}
        </div>
        <article class="ap-sample" style={{ color: theme.ink, background: theme.paper, fontFamily: font }}>
          <strong>Sample heading</strong>
          <p>Your text looks like this, with <span style={{ color: colors.link, textDecoration: 'underline' }}>a link</span> in it.</p>
          <p style={{ color: colors.muted }}>Smaller notes are a little lighter.</p>
          <span class="ap-button" style={{ color: colors['on-accent'], background: colors.accent }}>A button</span>
        </article>
      </div>
      <Button onClick={() => change({ ...draft, theme: current ? plainTheme(true) : null })}>Reset theme</Button>
    </>
  );
}
