import { Container, getContainer } from "@cloudflare/containers";

export interface Env {
  SANDBOX: DurableObjectNamespace;
  COOKIE_SECRET: string;
}

const COOKIE = "gesso_sandbox";
const MAX_AGE = 2 * 60 * 60;
const IDLE = "1h";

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

async function mac(secret: string, id: string): Promise<string> {
  const sig = await crypto.subtle.sign("HMAC", await keyOf(secret), new TextEncoder().encode(id));
  return hex(sig);
}

function equal(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

function cookieValue(header: string | null): string | null {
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

async function sandboxId(
  request: Request,
  secret: string,
): Promise<{ id: string; setCookie?: string }> {
  const raw = cookieValue(request.headers.get("Cookie"));
  if (raw) {
    const [id, found] = raw.split(".");
    if (id && found && bytes(id)?.length === 16) {
      const expect = await mac(secret, id);
      if (equal(found, expect)) return { id };
    }
  }
  const id = newId();
  const token = `${id}.${await mac(secret, id)}`;
  return {
    id,
    setCookie: `${COOKIE}=${token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=${MAX_AGE}`,
  };
}

export class Sandbox extends Container {
  defaultPort = 4848;
  sleepAfter = IDLE;
  enableInternet = false;
  envVars = {
    GESSO_PLAYGROUND: "true",
    GESSO_ADDR: "0.0.0.0:4848",
    GESSO_ORIGIN: "https://playground.gessocms.com",
    GESSO_RP_ID: "playground.gessocms.com",
  };

  override async onStart(): Promise<void> {
    await this.schedule(MAX_AGE, "expire");
  }

  async expire(): Promise<void> {
    await this.destroy();
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (!env.COOKIE_SECRET || env.COOKIE_SECRET.length < 16) {
      return new Response("playground is missing COOKIE_SECRET", { status: 500 });
    }
    const { id, setCookie } = await sandboxId(request, env.COOKIE_SECRET);
    const container = getContainer(env.SANDBOX, id);
    const response = await container.fetch(request);
    if (!setCookie) return response;
    const headers = new Headers(response.headers);
    headers.append("Set-Cookie", setCookie);
    return new Response(response.body, {
      status: response.status,
      statusText: response.statusText,
      headers,
    });
  },
};
