const ALPHA = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';

/** 26-character Crockford id, same alphabet as server ULIDs. */
export function newNodeId(): string {
  const bytes = new Uint8Array(26);
  crypto.getRandomValues(bytes);
  let s = '';
  for (const b of bytes) s += ALPHA[b & 31];
  return s;
}

const MAX_TEXT_BYTES = 32 * 1024;

/** Truncate to the server string cap without splitting a UTF-8 character. */
export function clipUtf8(text: string): string {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= MAX_TEXT_BYTES) return text;
  let n = MAX_TEXT_BYTES;
  while (n > 0 && (bytes[n] & 0xc0) === 0x80) n -= 1;
  return new TextDecoder().decode(bytes.subarray(0, n));
}
