import { describe, expect, it } from 'vitest';
import { reached, type Location } from './api';
import { locationsIn, readTable, tableOf } from './csv';

const one = (more: Partial<Location>) => ({ id: 'a', name: 'Austin', groups: [], values: {}, ...more }) as Location;

describe('a table of locations', () => {
  it('reads what spreadsheets write', () => {
    expect(readTable('\uFEFFname;city\r\n"Austin; North";"6th ""Street"""\r\n;\r\nReno;Reno')).toEqual([
      ['name', 'city'], ['Austin; North', '6th "Street"'], ['Reno', 'Reno'],
    ]);
    expect(readTable('name\tcity\nWaco\t"two\nlines"')).toEqual([['name', 'city'], ['Waco', 'two\nlines']]);
  });

  it('comes back as it was saved', () => {
    const saved = tableOf([one({ groups: ['Texas', 'With parking'], zone: 'America/Chicago', values: { city: '=Austin', phone: '+1 (555) 0100' } })], ['city', 'phone']);
    // A spreadsheet must not run a cell, but a telephone number is none.
    expect(saved).toContain("'=Austin,+1 (555) 0100");
    expect(locationsIn(readTable(saved), ['city', 'phone'])).toMatchObject({
      strange: [], rows: [{ name: 'Austin', groups: ['Texas', 'With parking'], zone: 'America/Chicago', values: { city: '=Austin', phone: '+1 (555) 0100' } }],
    });
  });

  it('says which columns mean nothing, and leaves alone what has no column', () => {
    const found = locationsIn(readTable('Name,City,Fax\nAustin,Austin,1\n,x,'), ['city', 'phone']);
    expect(found).toMatchObject({ strange: ['fax'], read: [{ column: 'Name', key: 'name', name: 'Name', example: 'Austin' }, { column: 'City', key: 'city', name: '{city}', example: 'Austin' }], rows: [{ name: 'Austin', groups: undefined, values: { city: 'Austin' } }] });
    expect(locationsIn(readTable('city\nAustin'), ['city'])).toBeUndefined();
  });
});

it('knows whom a rule means, as the server does', () => {
  const all = [{ id: 'a', groups: ['Texas'] }, { id: 'b', groups: ['Texas'] }, { id: 'c', groups: [] }];
  const groups = [{ id: 't', name: 'Texas' }];
  expect(reached({ only: false }, all, groups)).toEqual(['a', 'b', 'c']);
  expect(reached({ only: false, groups: ['t'], but: ['b'] }, all, groups)).toEqual(['b', 'c']);
  expect(reached({ only: true, groups: ['t'], but: ['a'], locations: ['c'] }, all, groups)).toEqual(['b', 'c']);
});
