import { expect, it } from 'vitest';
import { insertMention, matching, mentionAt } from './mentions';

const names = ['Ann Lee', 'Anna', 'Bo Andersson', 'Cy'];

it('notices a name being typed after an @ that starts a word', () => {
  expect(mentionAt('Hi @an', 6)).toEqual({ start: 3, query: 'an' });
  expect(mentionAt('@', 1)).toEqual({ start: 0, query: '' });
  expect(mentionAt('(@Ann Le', 8)).toEqual({ start: 1, query: 'Ann Le' });
  expect(mentionAt('write to ann@example.com', 24)).toBeUndefined();
  expect(mentionAt('Hi @an', 2)).toBeUndefined();
  expect(mentionAt('@Ann\nnext', 9)).toBeUndefined();
});

it('suggests people by the start of any part of their name', () => {
  expect(matching(names, 'an')).toEqual(['Ann Lee', 'Anna', 'Bo Andersson']);
  expect(matching(names, 'Ann L')).toEqual(['Ann Lee']);
  expect(matching(names, 'cy ')).toEqual([]);
  expect(matching(names, 'Ann Lee, please look')).toEqual([]);
  expect(matching(names, '')).toHaveLength(4);
  expect(matching(['Ann', 'Ann Lee'], 'ann')).toEqual(['Ann', 'Ann Lee']);
  expect(matching(['Ann', 'Ann Lee'], 'ann '), 'Ann was chosen').toEqual([]);
});

it('puts the chosen name in place of what was typed', () => {
  expect(insertMention('Hi @an there', 6, 'Ann Lee')).toEqual({ text: 'Hi @Ann Lee there', caret: 12 });
  expect(insertMention('nothing', 7, 'Ann')).toEqual({ text: 'nothing', caret: 7 });
});
