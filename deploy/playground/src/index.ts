import { Container, getContainer } from "@cloudflare/containers";
import {
  clientIp,
  cookieValue,
  isBot,
  MAX_AGE,
  mintCookie,
  readCookie,
  ROBOTS_TXT,
  skipContainer,
} from "./guard";

export interface Env {
  SANDBOX: DurableObjectNamespace;
  COOKIE_SECRET: string;
  NEW_SANDBOX: RateLimit;
}

const IDLE = "1h";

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
    let until = await this.ctx.storage.get<number>("until");
    if (until == null) {
      until = Date.now() + MAX_AGE * 1000;
      await this.ctx.storage.put("until", until);
      await this.schedule(new Date(until), "expire");
    } else if (Date.now() >= until) {
      await this.destroy();
    }
  }

  override async fetch(request: Request): Promise<Response> {
    const until = await this.ctx.storage.get<number>("until");
    if (until != null && Date.now() >= until) {
      this.ctx.waitUntil(this.destroy());
      return new Response("This playground has ended.", { status: 403 });
    }
    return super.fetch(request);
  }

  async expire(): Promise<void> {
    await this.destroy();
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/robots.txt") {
      return new Response(ROBOTS_TXT, {
        headers: { "content-type": "text/plain; charset=utf-8" },
      });
    }
    if (isBot(request.headers.get("user-agent")) || skipContainer(url.pathname)) {
      return new Response(null, { status: 404 });
    }
    if (!env.COOKIE_SECRET || env.COOKIE_SECRET.length < 16) {
      return new Response("playground is missing COOKIE_SECRET", { status: 500 });
    }
    const raw = cookieValue(request.headers.get("Cookie"));
    const existing = await readCookie(raw, env.COOKIE_SECRET);
    let id: string;
    let setCookie: string | undefined;
    if (existing) {
      id = existing;
    } else {
      const { success } = await env.NEW_SANDBOX.limit({ key: clientIp(request) });
      if (!success) {
        return new Response("Too many playgrounds from your network. Try again in a minute.", {
          status: 429,
        });
      }
      const minted = await mintCookie(env.COOKIE_SECRET);
      id = minted.id;
      setCookie = minted.setCookie;
    }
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
