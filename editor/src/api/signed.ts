/** Longer than this without a key or a click, and requests are the page's own. */
const ALONE_MS = 60_000;
let touched = 0;

/** Notice that somebody is there. The server ends sessions nobody uses, and a page that saves or asks by itself is no use. */
export function watchInput(on: EventTarget, now: () => number = () => performance.now()): () => boolean {
  touched = now();
  const mark = () => { touched = now(); };
  for (const kind of ['pointerdown', 'keydown', 'wheel', 'input']) on.addEventListener(kind, mark, { capture: true, passive: true });
  return () => now() - touched > ALONE_MS;
}

const READS = /^(?:GET|HEAD)$/i;

/**
 * `send`, telling the server with every write who this page was loaded for. Somebody else can sign in
 * in another tab. The server refuses the write then, instead of saving it under their name.
 */
export function signed(send: typeof fetch, user: () => string | undefined, alone = () => false): typeof fetch {
  return (input, init) => {
    if (typeof input !== 'string' || !input.startsWith('/api/')) return send(input, init);
    const id = user();
    const writes = !!init?.method && !READS.test(init.method);
    const unattended = alone();
    if (!(id && writes) && !unattended) return send(input, init);
    const headers = new Headers(init?.headers);
    if (id && writes) headers.set('x-gesso-user', id);
    if (unattended) headers.set('x-gesso-unattended', '1');
    return send(input, { ...init, headers });
  };
}
