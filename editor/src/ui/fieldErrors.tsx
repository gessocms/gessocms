import type { VNode } from 'preact';
import { useLayoutEffect, useState } from 'preact/hooks';
import { useArrived } from './arrived';
import { messageOf } from '../api/message';
import { isRecord } from '../state/guards';
import { t } from '../words';

/** What went wrong with a form, and at which of its fields. */
export interface Problem {
  field: string;
  message: string;
}

/** The server's shortest answers, in words that say what to do. */
const PLAIN: Record<string, string> = {
  required: t('ui.fieldErrors.fill_in_this_field'),
  'too long': t('ui.fieldErrors.this_is_too_long'),
  'too many': t('ui.fieldErrors.there_are_too_many_of'),
  'invalid slug': t('ui.fieldErrors.use_lowercase_letters_numbers_and'),
  'invalid email': t('ui.fieldErrors.enter_an_email_address_such'),
  'invalid name': t('ui.fieldErrors.enter_a_name_of_up'),
};
/** Answers about one input that do not say which. */
const ABOUT: Record<string, string> = { 'invalid email': 'email', 'invalid name': 'name' };

function plain(message: string): string {
  if (Object.hasOwn(PLAIN, message)) return PLAIN[message];
  if (/^\w+ is not allowed$/i.test(message)) return t('ui.fieldErrors.use_a_public_https_address');
  if (/^invalid [\w ]+$/.test(message)) return t('ui.fieldErrors.this_is_not_a_valid', { message: message.slice(8) });
  return message;
}

export function problemOf(cause: unknown): Problem {
  const text = (key: string) => (isRecord(cause) && typeof cause[key] === 'string' ? cause[key] : '');
  // The words of an error are for people only when messageOf says so. The browser has its own for no connection.
  const said = cause instanceof Error || cause instanceof DOMException ? '' : text('message');
  const message = said || messageOf(cause);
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

  useArrived(problem?.message, () => setProblem(null));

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
