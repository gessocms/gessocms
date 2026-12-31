export const COOKIE = "gesso_sandbox";
export const MAX_AGE = 2 * 60 * 60;
export const ROBOTS_TXT = "User-agent: *\nDisallow: /\n";

const BOT =
  /googlebot|bingbot|yandex|baiduspider|duckduckbot|slurp|facebookexternalhit|twitterbot|linkedinbot|applebot|semrush|ahrefs|mj12bot|dotbot|petalbot|bytespider|gptbot|claudebot|ccbot|amazonbot|crawler|spider/i;
const SKIP = new Set(["/favicon.ico", "/sitemap.xml", "/apple-touch-icon.png"]);

function hex(bytes: ArrayBuffer | Uint8Array): string {
  const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  return [...view].map((b) => b.toString(16).padStart(2, "0")).join("");
}

function bytes(hexStr: string): Uint8Array | null {
  if (hexStr.length % 2 !== 0 || /[^0-9a-f]/i.test(hexStr)) return null;
  const out = new Uint8Array(hexStr.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(hexStr.slice(i * 2, i * 2 + 2), 16);
  return out;
}

async function keyOf(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
}

async function mac(secret: string, payload: string): Promise<string> {
  const sig = await crypto.subtle.sign(
    "HMAC",
    await keyOf(secret),
    new TextEncoder().encode(payload),
  );
  return hex(sig);
}

function equal(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

export function cookieValue(header: string | null): string | null {
  if (!header) return null;
  for (const part of header.split(";")) {
    const [name, ...rest] = part.trim().split("=");
    if (name === COOKIE) return rest.join("=");
  }
  return null;
}

function newId(): string {
  const raw = new Uint8Array(16);
  crypto.getRandomValues(raw);
  return hex(raw);
}

export function nowSec(now = Date.now()): number {
  return Math.floor(now / 1000);
}

export async function readCookie(
  raw: string | null,
  secret: string,
  now = nowSec(),
): Promise<string | null> {
  if (!raw) return null;
  const parts = raw.split(".");
  if (parts.length !== 3) return null;
  const [id, expStr, found] = parts;
  const exp = Number(expStr);
  if (!id || bytes(id)?.length !== 16) return null;
  if (!Number.isInteger(exp) || exp <= now) return null;
  const expect = await mac(secret, `${id}.${exp}`);
  if (!equal(found, expect)) return null;
  return id;
}

export async function mintCookie(
  secret: string,
  now = nowSec(),
): Promise<{ id: string; setCookie: string }> {
  const id = newId();
  const exp = now + MAX_AGE;
  const token = `${id}.${exp}.${await mac(secret, `${id}.${exp}`)}`;
  return {
    id,
    setCookie: `${COOKIE}=${token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=${MAX_AGE}`,
  };
}

export function isBot(ua: string | null): boolean {
  return BOT.test(ua ?? "");
}

export function skipContainer(pathname: string): boolean {
  if (pathname === "/robots.txt") return true;
  if (SKIP.has(pathname)) return true;
  if (pathname.endsWith(".xml") || pathname.endsWith(".ico")) return true;
  return false;
}

export function clientIp(request: { headers: { get(name: string): string | null } }): string {
  return request.headers.get("CF-Connecting-IP") || request.headers.get("X-Forwarded-For") || "0";
}
