/** While somebody is there, the server hears of it this often at most. */
const TELL_MS = 60_000;
/** A page moves and scrolls without anybody, so only what a hand does counts. */
const INPUT = ['pointerdown', 'pointermove', 'touchmove', 'keydown', 'wheel', 'input', 'drop'];

/**
 * Tell the server when somebody uses this page. It ends sessions nobody uses, and goes by nothing
 * else: a tab that saves or asks by itself is not in use, and somebody who only reads and scrolls is.
 */
export function tellUse(page: Window, user: () => string | undefined, now: () => number = () => performance.now()): void {
  let told = -Infinity;
  const used = () => {
    if (now() - told < TELL_MS || !user()) return;
    told = now();
    fetch('/api/auth/me', { headers: { 'x-gesso-in-use': '1' } }).catch(() => {});
  };
  const onInput = (e: Event) => {
    // Browsers report a pointer that rests when the page moves below it.
    const { movementX: x, movementY: y } = e as PointerEvent;
    if (e.isTrusted && !(e.type === 'pointermove' && x === 0 && y === 0)) used();
  };
  for (const kind of INPUT) page.addEventListener(kind, onInput, { capture: true, passive: true });
  // The canvas and the previews are documents of their own and say so themselves (canvas/runtime.ts).
  page.addEventListener('message', ({ data, source }: MessageEvent) => {
    if (data?.type === 'gesso:used' && [...page.document.querySelectorAll('iframe')].some((f) => f.contentWindow === source)) used();
  });
  // Without scripts a frame can't. The focus goes there when somebody clicks in it.
  page.addEventListener('blur', () => {
    if (page.document.activeElement?.matches('iframe:not([sandbox~=allow-scripts])')) used();
  });
}

const READS = /^(?:GET|HEAD)$/i;

/**
 * `send`, telling the server with every write who this page was loaded for. Somebody else can sign in
 * in another tab. The server refuses the write then, instead of saving it under their name.
 */
export function signed(send: typeof fetch, user: () => string | undefined): typeof fetch {
  return (input, init) => {
    if (typeof input !== 'string' || !input.startsWith('/api/')) return send(input, init);
    const id = user();
    if (!id || !init?.method || READS.test(init.method)) return send(input, init);
    const headers = new Headers(init.headers);
    headers.set('x-gesso-user', id);
    return send(input, { ...init, headers });
  };
}
