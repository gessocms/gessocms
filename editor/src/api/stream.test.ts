// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest';

type Stream = typeof import('./stream');
let stream: Stream;
let made: Fake[] = [];
let hidden = false;

class Fake extends EventTarget {
  readyState = 0;
  constructor(public url: string) {
    super();
    made.push(this);
  }
  close() { this.readyState = 2; }
  say(type: string, data?: object) {
    if (type === 'open') this.readyState = 1;
    this.dispatchEvent(data ? new MessageEvent(type, { data: JSON.stringify(data) }) : new Event(type));
  }
}
const live = () => made.filter(({ readyState }) => readyState !== 2);
const show = (seen: boolean) => {
  hidden = !seen;
  document.dispatchEvent(new Event('visibilitychange'));
};

beforeEach(async () => {
  vi.useFakeTimers();
  vi.resetModules();
  made = [];
  hidden = false;
  vi.stubGlobal('EventSource', Fake);
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  stream = await import('./stream');
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('opens nothing by itself, and one connection for all that a tab wants to hear', () => {
  expect(made).toHaveLength(0);
  const desk = stream.hearDesk();
  const draft = stream.hearDraft({ kind: 'page', id: 'p', client: 'me' });
  expect(live().map(({ url }) => url)).toEqual(['/api/editor/stream?client=me&page=p']);
  live()[0].say('open');
  expect([stream.hears('p'), stream.hears('q')]).toEqual([true, false]);
  draft();
  expect(live()[0].url).not.toContain('page=');
  desk();
  expect(live()).toEqual([]);
});

it('lets go while nobody can see the tab, and comes back with it', () => {
  stream.hearDraft({ kind: 'item', id: 'i', client: 'me' });
  show(false);
  expect(live()).toEqual([]);
  expect(stream.hears('i')).toBe(false);
  show(true);
  expect(live()).toHaveLength(1);
  dispatchEvent(new Event('pagehide'));
  expect(live()).toEqual([]);
});

it('hands on what the server says', () => {
  const heard: unknown[] = [];
  const listen = (event: Event) => heard.push((event as CustomEvent).detail);
  addEventListener('gesso:draft', listen);
  stream.hearDraft({ kind: 'page', id: 'p', client: 'me' });
  live()[0].say('draft', { id: 'p', revision: 4, talk: '1' });
  removeEventListener('gesso:draft', listen);
  expect(heard).toEqual([{ id: 'p', revision: 4, talk: '1' }]);
  // A panel that opens now starts from there.
  expect(stream.heardLast()).toEqual(heard[0]);
});

it('says so when there is no place left, and asks again after a minute', () => {
  const quiet = vi.fn();
  addEventListener('gesso:quiet', quiet);
  stream.hearDraft({ kind: 'page', id: 'p', client: 'me' });
  const [first] = made;
  first.readyState = 2;
  first.say('error');
  expect(quiet).toHaveBeenCalledOnce();
  expect(live()).toEqual([]);
  vi.advanceTimersByTime(59_000);
  expect(made).toHaveLength(1);
  vi.advanceTimersByTime(2_000);
  expect(live()).toHaveLength(1);
  removeEventListener('gesso:quiet', quiet);
});
