const ALPHABET = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

/** An id like the server's own (a ULID), for an item that is written before the server knows of it. */
export function newItemId(now = Date.now()): string {
  let time = '';
  for (let i = 0, rest = now; i < 10; i++, rest = Math.floor(rest / 32)) time = ALPHABET[rest % 32] + time;
  return time + Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => ALPHABET[byte % 32]).join('');
}
