import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { Whereabouts, whoIsAt } from './whereabouts';

let asked: string[];
beforeEach(() => {
  vi.useFakeTimers();
  asked = [];
  vi.stubGlobal('fetch', async (url: string) => void asked.push(url));
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('says where somebody writes only while others are there', async () => {
  const me = new Whereabouts(() => '/presence?client=t');
  me.at('body/1');
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked).toEqual([]);
  me.met(true);
  me.at('body/2');
  me.at('body/3');
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked).toEqual(['/presence?client=t&place=body%2F3']);
  me.at('body/3');
  me.met(true);
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked).toHaveLength(1);
  // The next person who comes hears it too.
  me.met(false);
  me.met(true);
  await vi.advanceTimersByTimeAsync(5000);
  expect(asked).toHaveLength(2);
  expect(vi.getTimerCount()).toBe(0);
});

it('finds who writes in a field or one of its paragraphs', () => {
  const people = [{ name: 'Ana', you: false, place: 'body/2' }, { name: 'Bo', you: true, place: 'body/1' }, { name: 'Cy', you: false, place: 'bodywork' }, { name: 'Di', you: false }];
  expect(whoIsAt(people, 'body').map(({ name }) => name)).toEqual(['Ana']);
  expect(whoIsAt(people, '')).toEqual([]);
});
