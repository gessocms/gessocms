import { useState } from 'preact/hooks';
import type { ComponentChildren } from 'preact';
import { messageOf } from '../api/message';
import { t } from '../words';

/** What somebody can get help with. */
export type Want =
  /** `text` is HTML, unless `form` says that it is plain. `part` when only the selected words are meant. `about` names what they belong to. */
  | { what: 'text'; text: string; form?: 'rich' | 'plain' | 'line'; part?: boolean; about?: string }
  | { what: 'picture'; media: string }
  /** `keep` when it goes into a note, and not only to whoever asks. */
  | { what: 'summary'; kind: 'page' | 'item'; id: string; keep: boolean }
  | { what: 'page' }
  | { what: 'entry'; collection: string; one: string };

/** Formatted text comes with where it goes. */
export interface Answer {
  text: string;
  /** Something new, and not another version of what is there. */
  added?: boolean;
}

/** Whether this person has entered a key. Without one, nothing in the editor speaks of AI. */
export const assisted = () => globalThis.__gesso?.ai === true;

/** Ask, and wait for what the person accepts. Nothing comes of a closed window. */
export async function assist(want: Want): Promise<Answer | undefined> {
  const url = './assist.js';
  const m: typeof import('./Assist') = await (import.meta.env.DEV ? import('./Assist') : import(/* @vite-ignore */ url));
  return m.ask(want);
}

/** The button that asks. `want` is read when it is pressed. */
export function AskAi({ want, done, children, class: look = 'content-link', disabled }: {
  want: () => Want;
  done?: (text: string) => void;
  children: ComponentChildren;
  class?: string;
  disabled?: boolean;
}) {
  const [error, fail] = useState('');
  if (!assisted()) return null;
  return (
    <>
      <button type="button" class={look} disabled={disabled} title={t('assist.offer.withAi')} onClick={() => {
        fail('');
        assist(want()).then((answer) => answer && done?.(answer.text), (cause) => fail(messageOf(cause)));
      }}>{children}</button>
      {error && <span class="field-error" role="alert">{error}</span>}
    </>
  );
}
