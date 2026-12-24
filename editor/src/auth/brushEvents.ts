import type { Live } from './brush';

/** The name and the email address. Every other field counts as secret. */
const PLAIN = '[autocomplete=name], [autocomplete=username]';

export const isSecret = (field: Element | null) => !!field?.matches('input, textarea') && !field.matches(PLAIN);

/**
 * All that the brush learns from an event in the form: that a secret has the
 * focus, or that something was typed. Never what.
 */
export function overhear(e: Event, brush: Live | null, secret: (on: boolean) => void, busy: boolean) {
  const field = e.target as Element;
  if (e.type === 'focusin') secret(isSecret(field));
  // A field also loses the focus while its answer is on the way.
  else if (e.type === 'focusout') secret(busy && isSecret(field));
  else if (field.matches(PLAIN)) brush?.typed();
}
