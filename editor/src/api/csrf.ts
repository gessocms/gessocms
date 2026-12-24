/** CSRF token from the `gesso_csrf` cookie. Shared by editor writes. */
export function csrfFromCookie(cookie: string): string {
  return /(?:^|;\s*)gesso_csrf=([^;]*)/.exec(cookie)?.[1] ?? '';
}

export function headers(cookie: string): HeadersInit {
  return { 'content-type': 'application/json', 'x-csrf-token': csrfFromCookie(cookie) };
}
