import { describe, expect, test } from 'vitest';
import { askedFor, command, most, preselected, toolsUpTo, wayBack, type Offered } from './logic';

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
