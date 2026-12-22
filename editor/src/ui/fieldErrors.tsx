import type { VNode } from 'preact';
import { useLayoutEffect, useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { isRecord } from '../state/guards';

/** What went wrong with a form, and at which of its fields. */
export interface Problem {
  field: string;
  message: string;
}

/** The server's shortest answers, in words that say what to do. */
const PLAIN: Record<string, string> = {
  required: 'Fill in this field.',
  'too long': 'This is too long.',
  'too many': 'There are too many of these already.',
  'invalid slug': 'Use lowercase letters, numbers, and hyphens.',
  'invalid email': 'Enter an email address, such as name@example.com.',
  'invalid name': 'Enter a name of up to 64 characters.',
};
/** Answers about one input that do not say which. */
const ABOUT: Record<string, string> = { 'invalid email': 'email', 'invalid name': 'name' };

function plain(message: string): string {
  if (Object.hasOwn(PLAIN, message)) return PLAIN[message];
  if (/^\w+ is not allowed$/i.test(message)) return 'Use a public https:// address. Addresses inside a private network are refused.';
  if (/^invalid [\w ]+$/.test(message)) return `This is not a valid ${message.slice(8)}. Check it and try again.`;
  return message;
}

export function problemOf(cause: unknown): Problem {
  const text = (key: string) => (isRecord(cause) && typeof cause[key] === 'string' ? cause[key] : '');
  const message = text('message') || messageOf(cause);
  return { field: text('field') || (ABOUT[message] ?? ''), message: plain(message) };
}

/** A refusal by the form itself, before anything is sent. */
export const fieldProblem = (field: string, message: string) => Object.assign(new Error(message), { field });

let count = 0;

export interface FieldErrors {
  /** Spread on the control of `field`. `hint` is the id of a text that already describes it. */
  at: (field: string, hint?: string) => { 'aria-invalid'?: true; 'aria-describedby'?: string };
  /** The message, for right after that control. */
  note: (field: string) => VNode | null;
  /** The message when it is about no field on screen, for next to the button. */
  rest: () => VNode | null;
  /** Show a failed request, or a refusal made with `fieldProblem`. */
  fail: (cause: unknown) => void;
  clear: () => void;
}

/**
 * Show what the server refused at the field it is about, and move the focus
 * there. `names` maps field names of the server to those of the form.
 */
export function useFieldErrors(names: Record<string, string> = {}): FieldErrors {
  const [id] = useState(() => `problem-${++count}`);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [homeless, setHomeless] = useState(false);

  useLayoutEffect(() => {
    if (!problem) return;
    const control = document.querySelector<HTMLElement>(`[aria-describedby~="${id}"]`);
    if (!control && !homeless) return setHomeless(true);
    const target = control ?? document.getElementById(id);
    const folded = target?.closest('details');
    if (folded) folded.open = true;
    target?.focus({ preventScroll: true });
    // In the middle, where no sticky bar covers it.
    target?.scrollIntoView({ block: 'center' });
  }, [problem, homeless]);

  const text = (extra: { tabIndex?: number } = {}) => (
    <span id={id} class="field-error" role="alert" {...extra}>
      {problem!.message}
    </span>
  );
  return {
    at: (field, hint) =>
      problem?.field === field && field
        ? { 'aria-invalid': true, 'aria-describedby': hint ? `${id} ${hint}` : id }
        : { 'aria-describedby': hint },
    note: (field) => (problem?.field === field && field && !homeless ? text() : null),
    rest: () => (problem && homeless ? text({ tabIndex: -1 }) : null),
    fail: (cause) => {
      const found = problemOf(cause);
      setHomeless(false);
      setProblem({ ...found, field: names[found.field] ?? found.field });
    },
    clear: () => setProblem(null),
  };
}
