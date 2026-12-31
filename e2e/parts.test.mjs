import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parts } from './parts.mjs';

test('every file is in one part, also one that nobody has timed', () => {
  const files = ['long', 'middle', 'short', 'new', 'other'];
  for (const count of [1, 2, 3, 7]) {
    const all = parts(files, { long: 200, middle: 90, short: 2, gone: 500 }, count);
    assert.equal(all.length, count);
    assert.deepEqual(all.flatMap((part) => part.files).sort(), files.toSorted());
  }
});

test('no part has much more to do than another', () => {
  const [one, two] = parts(['a', 'b', 'c', 'd'], { a: 100, b: 60, c: 50, d: 10 }, 2);
  assert.deepEqual([one.takes, two.takes], [110, 110]);
});
