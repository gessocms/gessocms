import { describe, expect, test } from 'vitest';
import {
  askedFor, command, hasRoom, isFaulty, joined, most, preselected, replaces, toolsUpTo, wayBack, webAddress,
  type Asked, type Connection, type Faulty, type Offered,
} from './logic';
import { ending } from './notice';

const level = (name: Offered['level'], allowed = true): Offered => ({ level: name, allowed, tools: [`${name} tool`] });

describe('levels', () => {
  test('suggesting is chosen where it exists and the person may give it', () => {
    expect(preselected([level('look'), level('suggest'), level('publish')])).toBe('suggest');
    expect(preselected([level('look'), level('suggest', false)])).toBe('look');
    expect(preselected([level('look')])).toBe('look');
  });

  test('a level can do what the ones before it can', () => {
    const levels = [level('look'), level('suggest'), level('publish')];
    expect(toolsUpTo(levels, 'suggest')).toEqual(['look tool', 'suggest tool']);
    expect(most(levels)).toBe('publish');
    expect(most([])).toBe('look');
  });
});

test('the request of the app survives the way through the editor', () => {
  const query = 'client_id=https%3A%2F%2Fa.test%2Fc.json&state=a+b%26c';
  expect(askedFor('?connect=' + encodeURIComponent(query))).toBe(query);
  expect(askedFor('?page=1')).toBe('');
});

test('only web addresses are opened', () => {
  expect(wayBack({ redirect: 'http://127.0.0.1:1/callback?code=1' })).toBe('http://127.0.0.1:1/callback?code=1');
  expect(wayBack({ redirect: 'https://claude.ai/back' })).toBe('https://claude.ai/back');
  for (const reply of [{ redirect: 'javascript:alert(1)' }, { redirect: '/editor/' }, {}, null]) expect(wayBack(reply)).toBe('');
});

test('the command names the address', () => {
  expect(command('https://a.test/mcp')).toBe("claude mcp add --transport http gesso 'https://a.test/mcp'");
});

describe('the question on the consent page', () => {
  const asked = (more: Partial<Asked>): Asked => ({
    app: 'A', from: 'a.test', returnTo: 'a.test', local: false, site: 'S', person: 'P', levels: [], same: null, full: false, ...more,
  });
  const same = { count: 1, createdAt: 1, lastUsedAt: null };

  test('a request with a mistake waits for the person', () => {
    const faulty: Faulty = { app: 'A', from: 'a.test', returnTo: 'a.test', local: false, problem: 'Wrong.', back: 'https://a.test/?error=x' };
    expect(isFaulty(faulty)).toBe(true);
    expect(isFaulty(asked({}))).toBe(false);
    // Only `redirect` is followed at once, and only the answer to a button has it.
    expect(wayBack(faulty)).toBe('');
    expect(webAddress(faulty.back)).toBe('https://a.test/?error=x');
    expect(webAddress('javascript:alert(1)')).toBe('');
  });

  test('an earlier connection is replaced unless the app can run on two computers', () => {
    expect(replaces(asked({ same }))).toBe(true);
    expect(replaces(asked({ same, local: true }))).toBe(false);
    expect(replaces(asked({}))).toBe(false);
  });

  test('replacing makes room', () => {
    expect(hasRoom(asked({}), false)).toBe(true);
    expect(hasRoom(asked({ full: true }), true)).toBe(false);
    expect(hasRoom(asked({ full: true, same }), false)).toBe(false);
    expect(hasRoom(asked({ full: true, same }), true)).toBe(true);
  });
});

test('a part of the list adds only what is new', () => {
  const [a, b, c] = ['a', 'b', 'c'].map((id) => ({ id }) as Connection);
  expect(joined([a, b], [b, c])).toEqual([a, b, c]);
});

test('ending sessions says what happens to apps and keys', () => {
  expect(ending.question(0, true)).toBe('');
  expect(ending.question(1, true)).toContain('1 AI app or key will be disconnected');
  expect(ending.question(2, false)).toContain('2 AI apps and keys will keep access');
});
