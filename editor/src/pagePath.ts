/** Path of the Gesso page at this address, `''` for the home page. Undefined for anything else. */
export function pagePath(pathname: string): string | undefined {
  const match = /^\/(?:((?:[a-z0-9-]+\/)*[a-z0-9-]+)\/?)?$/.exec(pathname.replace(/\/index\.html$/, '/'));
  return match ? (match[1] ?? '') : undefined;
}
