import { options } from 'preact';
import { afterEach, vi } from 'vitest';

// Preact runs effects, and what they clean up after a component is gone, after the next frame. When a
// file ends before that, its page is already closed: `cancelAnimationFrame` and `removeEventListener`
// are no longer there, and the run fails with an error that belongs to no test. So here the same
// effects wait for the same frame, and what still waits when a test ends happens then, on its page.
// This hook comes first, so it runs after those of the tests, which take their components away.
const waiting = new Set<() => void>();

options.requestAnimationFrame = (flush) => {
  const run = () => {
    if (waiting.delete(run)) flush();
  };
  const painted = () => setTimeout(run);
  waiting.add(run);
  if (typeof requestAnimationFrame === 'function') requestAnimationFrame(painted);
  // As long as Preact waits for a frame that does not come.
  setTimeout(painted, 35);
};

afterEach(() => {
  for (const run of waiting) run();
});

// A second is not enough for a screen that loads its parts while other work keeps the computer busy.
const waitFor = vi.waitFor.bind(vi);
vi.waitFor = (check, how) => waitFor(check, typeof how === 'number' ? how : { timeout: 10_000, ...how });
