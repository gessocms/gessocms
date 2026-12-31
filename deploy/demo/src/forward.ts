/** Strip client X-Forwarded-For and set it from CF-Connecting-IP. Keep Host. */
export function visitorHeaders(incoming: Headers): Headers {
  const headers = new Headers(incoming);
  headers.delete("X-Forwarded-For");
  const ip = incoming.get("CF-Connecting-IP");
  if (ip) headers.set("X-Forwarded-For", ip);
  return headers;
}

/**
 * Request for the container: HTTP to the visitor's host (Gesso 421s if the
 * name is rewritten to `container`) with the visitor's Host header unchanged.
 */
export function containerRequest(request: Request): Request {
  const url = new URL(request.url);
  url.protocol = "http:";
  const init: RequestInit & { duplex?: "half" } = {
    method: request.method,
    headers: visitorHeaders(request.headers),
    redirect: "manual",
  };
  if (request.body) {
    init.body = request.body;
    init.duplex = "half";
  }
  return new Request(url, init);
}

export const ROBOTS_TXT = "User-agent: *\nDisallow: /\n";
