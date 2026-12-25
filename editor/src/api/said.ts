/**
 * The server says everything in English, to everybody alike. A build in another language puts its own words in
 * where an answer comes in, so no screen has to know. They come with the first answer that says something (answers.ts).
 */

/** What the server said, by the words that stand in for it. */
const english = new Map<string, string>();

/** For the few places that go by what the server said. */
export const asSaid = (words: string): string => english.get(words) ?? words;

export const remember = (words: string, said: string): unknown => english.set(words, said);

/** Where the server names something itself. Anywhere else a name is somebody's own. */
export const NAMES = /\/(?:templates|versions|imports?|extensions|connect|presence|kits|backups|ai\/key)\b/;
const SAYS = /"(?:message|detail|why|reason|error|lastError|problem|hint)":"\S+ |"title":"\w+ \\"|"problems":\["|"note":"(?:New|Add) /;

function own(res: Response, path: string): Response {
  res.json = async () => {
    const said = await res.text();
    const answer: unknown = JSON.parse(said);
    if (!SAYS.test(said) && !NAMES.test(path)) return answer;
    const url = './answers.js';
    const { inWords }: typeof import('./answers') = await import(/* @vite-ignore */ url);
    return inWords(answer, path);
  };
  const clone = res.clone.bind(res);
  res.clone = () => own(clone(), path);
  return res;
}

export const answered =
  (send: typeof fetch): typeof fetch =>
  async (input, init) => {
    const res = await send(input, init);
    const says = typeof input === 'string' && input.startsWith('/api/') && res.headers.get('content-type')?.startsWith('application/json');
    return says ? own(res, input) : res;
  };

/** The same for an answer to a form or a line of a stream, which do not come in through `fetch`. */
export const ofForm = (res: Response, path: string): Response => (import.meta.env.LANGUAGE === 'en' ? res : own(res, path));
