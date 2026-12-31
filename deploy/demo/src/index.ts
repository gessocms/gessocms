import { DurableObject } from "cloudflare:workers";
import { containerRequest, ROBOTS_TXT } from "./forward";

export interface Env {
  DEMO: DurableObjectNamespace<Demo>;
}

const PORT = 4848;
const IDLE_MS = 20 * 60 * 1000;
const NAME = "demo";

export class Demo extends DurableObject<Env> {
  starting: Promise<void> | undefined;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    const container = ctx.container;
    if (container?.running) {
      void ctx.blockConcurrencyWhile(() => container.setInactivityTimeout(IDLE_MS));
    }
  }

  async fetch(request: Request): Promise<Response> {
    this.starting ??= this.startAndWait().finally(() => {
      this.starting = undefined;
    });
    await this.starting;
    return this.ctx.container!.getTcpPort(PORT).fetch(containerRequest(request));
  }

  private async startAndWait(): Promise<void> {
    const container = this.ctx.container!;
    if (!container.running) {
      container.start({
        image: container.images.base,
        instance: "standard-1",
        enableInternet: false,
      });
    }
    await container.setInactivityTimeout(IDLE_MS);

    const port = container.getTcpPort(PORT);
    let lastError: unknown;
    for (let attempt = 0; attempt < 150; attempt++) {
      try {
        const response = await port.fetch("http://container/healthz", {
          signal: AbortSignal.timeout(1000),
        });
        await response.body?.cancel();
        if (!response.ok) throw new Error(`healthz ${response.status}`);
        return;
      } catch (error) {
        lastError = error;
        await scheduler.wait(200);
      }
    }
    throw new Error("gesso did not answer /healthz", { cause: lastError });
  }
}

export default {
  fetch(request: Request, env: Env): Promise<Response> | Response {
    const url = new URL(request.url);
    if (url.pathname === "/robots.txt") {
      return new Response(ROBOTS_TXT, {
        headers: { "content-type": "text/plain; charset=utf-8" },
      });
    }
    return env.DEMO.getByName(NAME).fetch(request);
  },
} satisfies ExportedHandler<Env>;
