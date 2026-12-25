import { csrfFromCookie } from '../api/csrf';
import { ofForm } from '../api/said';
import { isRecord } from '../state/guards';
import { t } from '../words';

export interface Use {
  read: number;
  written: number;
  month: { asked: number; read: number; written: number };
}

/** Why there is no answer. `code` says what can be done about it. */
export class NoAnswer extends Error {
  constructor(message: string, readonly code = '', readonly used?: Use) {
    super(message);
  }
}

/** Reasons that go away in the AI settings, and not by asking again. */
export const inSettings = (code: string) => ['no_key', 'team_limit', 'key', 'model', 'address'].includes(code);

export interface Listening {
  signal: AbortSignal;
  /** Words, as the model writes them. */
  text: (piece: string) => void;
  /** The first answer did not fit. It writes another one, and `text` begins anew. */
  again: () => void;
}

const isUse = (value: unknown): value is Use => isRecord(value) && typeof value.read === 'number' && isRecord(value.month);
const said = (value: unknown) => (typeof value === 'string' ? value : '');

/** Ask the model of this person. Each line that comes says one thing that happened. */
export async function talk(siteId: string, ask: Record<string, unknown>, { signal, text, again }: Listening): Promise<{ done: Record<string, unknown>; used?: Use }> {
  const res = await fetch(`/api/editor/sites/${encodeURIComponent(siteId)}/ai/ask`, {
    method: 'POST',
    signal,
    headers: { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(document.cookie) },
    body: JSON.stringify(ask),
  });
  if (!res.ok || !res.body) {
    const problem: unknown = await res.json().catch(() => null);
    const { message, code } = isRecord(problem) ? problem : {};
    throw new NoAnswer(said(message) || t('api.request.that_didnt_work_try_again'), said(code));
  }
  const reader = res.body.pipeThrough(new TextDecoderStream()).getReader();
  let rest = '';
  for (;;) {
    const { done, value } = await reader.read();
    if (done) throw new NoAnswer(t('assist.talk.brokeOff'));
    const lines = (rest + value).split('\n');
    rest = lines.pop()!;
    for (const line of lines) {
      const event: unknown = JSON.parse(line);
      if (!isRecord(event)) continue;
      const used = isUse(event.used) ? event.used : undefined;
      if (typeof event.text === 'string') text(event.text);
      if (event.again) again();
      if (isRecord(event.done)) return { done: event.done, used };
      if (isRecord(event.error)) {
        // A line of a stream does not come in the way that `answered` knows.
        const { message, code } = (await ofForm(new Response(JSON.stringify(event.error)), '/ai/ask').json()) as Record<string, unknown>;
        throw new NoAnswer(said(message), said(code), used);
      }
    }
  }
}

/** What an answer cost, and the month so far. The provider charges by it. */
export function usedText({ read, written, month }: Use): string {
  const number = (n: number) => n.toLocaleString();
  return t('assist.talk.used', { tokens: number(read + written), month: number(month.read + month.written), count: month.asked, asked: number(month.asked) });
}
