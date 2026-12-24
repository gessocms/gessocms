/** Read why the provider sent somebody back, and take it out of the address. */
export function takeReason(): string {
  const url = new URL(location.href);
  const reason = url.searchParams.get('sso') ?? '';
  if (reason) {
    url.searchParams.delete('sso');
    history.replaceState(history.state, '', url.pathname + url.search + url.hash);
  }
  return reason;
}
