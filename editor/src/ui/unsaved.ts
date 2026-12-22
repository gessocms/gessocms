import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import { askBeforeBack } from './back';

export const LEAVE = 'Leave without saving? What you entered here will be lost.';
/** For a key or link that the server shows a single time. */
export const SHOWN_ONCE = 'Leave now? This will not be shown again, so copy it first.';

/** What would be lost, by the form or panel that holds it. */
const waiting = new Map<object, string>();
/** Address and history entry of the screen with the first of them. */
let here: { url: string; state: unknown } | null = null;

const warn = (event: BeforeUnloadEvent) => event.preventDefault();

let last: { event: Event; go: boolean } | undefined;
/** The browser has already gone Back or Forward: return when the answer is no. */
function hold(event: Event): boolean {
  if (last?.event !== event) {
    last = { event, go: !here || location.href === here.url || mayLeave() };
    if (!last.go) history.pushState(here!.state, '', here!.url);
  }
  return last.go;
}

function watch(form: object, question: string) {
  if (!waiting.size) {
    here = { url: location.href, state: history.state };
    addEventListener('beforeunload', warn);
    askBeforeBack(hold);
  }
  waiting.set(form, question);
}

function release(form: object) {
  if (!waiting.delete(form) || waiting.size) return;
  here = null;
  removeEventListener('beforeunload', warn);
  askBeforeBack();
}

/** Ask before the screen changes. True at once when everything is saved. */
export function mayLeave(): boolean {
  const [question] = waiting.values();
  return question === undefined || confirm(question);
}

/** Let the page go without another question, after the user has agreed. */
export function forgetUnsaved(): void {
  for (const form of [...waiting.keys()]) release(form);
}

export interface Unsaved {
  /** For the form's own Close, Cancel and Back buttons. */
  mayClose: () => boolean;
  /** Saved: a page load that follows in the same step does not warn. */
  done: () => void;
}

/**
 * Keep typed input from getting lost. While `dirty`, closing the tab, browser
 * Back and every way to another screen ask first.
 */
export function useUnsaved(dirty: boolean, question = LEAVE): Unsaved {
  const form = useRef({}).current;
  useLayoutEffect(() => {
    if (!dirty) return;
    watch(form, question);
    return () => release(form);
  }, [dirty, question]);
  return {
    mayClose: () => !waiting.has(form) || confirm(question),
    done: () => release(form),
  };
}

/**
 * For a dialog with several forms. It can open over a form with typed input,
 * which stays where it is, so only what was typed since then counts.
 */
export function useUnsavedInside(): Unsaved {
  const [below] = useState(() => new Set(waiting.keys()));
  const inside = () => [...waiting.keys()].filter((form) => !below.has(form));
  return {
    mayClose: () => {
      const [first] = inside();
      return !first || confirm(waiting.get(first));
    },
    done: () => inside().forEach(release),
  };
}

/** Whether a draft differs from what was loaded or saved. */
export const differs = (draft: unknown, saved: unknown) => JSON.stringify(draft) !== JSON.stringify(saved);
