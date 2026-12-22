const READS = /^(?:GET|HEAD)$/i;

/**
 * `send`, telling the server with every write who this page was loaded for. Somebody else can sign in
 * in another tab. The server refuses the write then, instead of saving it under their name.
 */
export function signed(send: typeof fetch, user: () => string | undefined): typeof fetch {
  return (input, init) => {
    const id = user();
    const writes = !!init?.method && !READS.test(init.method);
    if (!id || !writes || typeof input !== 'string' || !input.startsWith('/api/')) return send(input, init);
    const headers = new Headers(init.headers);
    headers.set('x-gesso-user', id);
    return send(input, { ...init, headers });
  };
}
