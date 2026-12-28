import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';
import { sources, SRC } from '../scripts/texts.mjs';

/** The folders with the screens of the workspace. */
const SCREENS = ['pages/', 'imports/', 'media/', 'auth/', 'collections/', 'look/', 'versions/', 'share/', 'connect/'];
const screens = () => sources().filter((file) => SCREENS.some((folder) => file.startsWith(folder)));
const places = (files, wrong) => files.flatMap((file) =>
  readFileSync(join(SRC, file), 'utf8').split('\n').flatMap((line, i) => (wrong(line, file) ? [`${file}:${i + 1}`] : [])));

it('takes the title of every screen from the frame', () => {
  // Signing in, letting an app in and the first setup have no menu around them, and a post has its own title.
  const own = ['auth/AuthGate.tsx', 'auth/Arrive.tsx', 'auth/Password.tsx', 'connect/Consent.tsx', 'connect/Visit.tsx', 'pages/Dashboard.tsx', 'collections/ItemEditor.tsx'];
  expect(places(screens(), (line, file) => /<h1\b/.test(line) && !own.includes(file)), 'Use Screen from ui/Screen.').toEqual([]);
});

it('knows two widths for a screen', () => {
  // The rest is narrower for a reason: the text of a post and the drawing of a phone.
  const known = ['.studio main.workspace', '.screen--form > .screen-body', '.phone-preview', '.preview-frame.is-phone iframe', '.item-main', '.item-missing', '.comments-filters select', '.library-tools .search-box', '.import-fields td'];
  const css = SCREENS.flatMap((folder) => readdirSync(join(SRC, folder)).filter((name) => name.endsWith('.css')).map((name) => folder + name));
  expect(places(css, (line) => /[{;]\s*max-width: \d{3,4}px/.test(line) && !known.some((name) => line.startsWith(name))), 'Leave the width to Screen, with or without `form`.').toEqual([]);
});

it('has one look for what went wrong, for waiting and for a cross', () => {
  // Signing in comes before the parts that the workspace shares.
  const early = ['auth/AuthGate.tsx', 'auth/Arrive.tsx', 'auth/Password.tsx', 'auth/SsoPanel.tsx'];
  const waits = (line, file) => /<p role="status">\{t\('[^']*\.(loading|reading)/i.test(line) && !early.includes(file);
  const bare = (line, file) => /<p role="alert">/.test(line) && !early.includes(file) && !/^\s*<p role="alert">$/.test(line);
  expect(places(screens(), bare), 'Use Problem or LoadError from ui/loaded.').toEqual([]);
  expect(places(screens(), (line) => /<LoadError\b.*\berror\}/.test(line)), 'Say it in own words, not in those of the server.').toEqual([]);
  expect(places(screens(), waits), 'Use Skeleton from ui/kit.').toEqual([]);
  expect(places(screens(), (line) => />[×✕]</.test(line)), 'Use Close from ui/controls.').toEqual([]);
});

it('writes a day and a time in one way', () => {
  // Only the hour, a day written out, and a day without a time zone.
  const known = ['ui/time.ts', 'versions/History.tsx', 'publish/DaysQuestion.tsx', 'collections/model.ts', 'pages/Calendar.tsx'];
  expect(places(sources(), (line, file) => /\b(dateStyle|timeStyle)\b|toLocale(Date|Time)String\(/.test(line) && !known.includes(file)), 'Use readable or shortDay from ui/time.').toEqual([]);
});
