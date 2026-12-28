// What a page weighs and how long the screen to change a post takes to open, in
// a real browser. Needs playwright-core, which e2e/ has, and a Chromium.
import { createRequire } from "node:module";
import { sleep } from "./http.mjs";
import { wire } from "./wire.mjs";

/** The way between the browser and the server, for the second look at the editor. */
export const LINE = { roundTripMs: 40, mbitPerSecond: 20 };

/**
 * Until each part can be seen, and a field has its text in it. Looks every 10 ms: the
 * wait of Playwright looks only every half second after a while.
 */
async function seen(parts, limit = 60_000) {
  const until = performance.now() + limit;
  for (const part of parts) {
    const one = part.filter({ visible: true }).first();
    for (;;) {
      const there = await one.evaluate((node) => !/^(INPUT|TEXTAREA)$/.test(node.tagName) || node.value !== "", undefined, { timeout: 1000 }).catch(() => false);
      if (there) break;
      if (performance.now() > until) throw new Error(`${part} is not there after ${limit / 1000} s`);
      await sleep(10);
    }
  }
}

/**
 * How long the screen to change a post takes, and with `pages` what the pages of the
 * website weigh. With `line` all of it goes over one of 40 ms and 20 Mbit/s.
 */
export async function browse(executablePath, { system, url, post, pages = true, line = null }) {
  const { chromium } = createRequire(new URL("../../e2e/package.json", import.meta.url))("playwright-core");
  // Nothing leaves this computer, as the browser finds no other one. `route` of
  // Playwright could refuse them too, but it switches the cache of the browser off
  // and sends every request through this program first.
  const slow = line && (await wire({ ...line, port: Number(new URL(url).port) }));
  // The address stays the same, so that a system takes the browser for the same one.
  const rules = slow ? `MAP ${new URL(url).host} 127.0.0.1:${slow.port}, MAP * ~NOTFOUND` : "MAP * ~NOTFOUND, EXCLUDE localhost";
  const browser = await chromium.launch({ executablePath, args: [`--host-resolver-rules=${rules}`] });
  // Another browser gives other times, and loads other files.
  const found = { chromium: browser.version() };
  try {
    /** A person who has never been here, or `state`, and what they load. */
    const person = async (storageState) => {
      const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, storageState });
      const elsewhere = new Set();
      // What a page wants from others is counted.
      context.on("request", (request) => {
        const to = new URL(request.url());
        if (to.hostname !== "localhost" && to.protocol.startsWith("http")) elsewhere.add(to.hostname);
      });
      const page = await context.newPage();
      const network = await context.newCDPSession(page);
      await network.send("Network.enable");
      const types = new Map();
      const kept = new Set();
      let sum;
      const again = () => (sum = { requests: 0, bytes: 0, cached: 0, kinds: {} });
      again();
      network.on("Network.requestServedFromCache", ({ requestId }) => kept.add(requestId));
      network.on("Network.responseReceived", ({ requestId, type, response }) => {
        if (response.url.startsWith("http")) types.set(requestId, type);
        if (response.fromDiskCache) kept.add(requestId);
      });
      network.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
        const type = types.get(requestId);
        if (!type) return;
        // Nobody was asked. One that the server had to confirm has some bytes.
        if (kept.has(requestId) && !encodedDataLength) return void sum.cached++;
        sum.requests++;
        sum.bytes += encodedDataLength;
        sum.kinds[type] = (sum.kinds[type] ?? 0) + encodedDataLength;
      });
      return { context, page, again, loaded: () => ({ ...structuredClone(sum), elsewhere: [...elsewhere] }) };
    };

    if (system.website && pages) {
      for (const [name, path] of [["post", system.website.post(post)], ["list", system.website.list]]) {
        const { context, page, loaded } = await person();
        await page.goto(url + path, { waitUntil: "networkidle" });
        found[`website ${name}`] = loaded();
        await context.close();
      }
    }
    if (system.admin) {
      const first = await person();
      await system.admin.enter(first.page, { url });
      // Once before it is measured, as with every address: the server may have to load it.
      await first.page.goto(url + system.admin.open(post), { waitUntil: "commit" });
      await seen(system.admin.ready(first.page, post));
      const state = await first.context.storageState();
      await first.context.close();

      // Signed in, on a computer that has loaded nothing yet, and then once more.
      const { context, page, again, loaded } = await person(state);
      const open = async () => {
        const from = performance.now();
        await page.goto(url + system.admin.open(post), { waitUntil: "commit" });
        await seen(system.admin.ready(page, post));
        return Math.round(performance.now() - from);
      };
      const firstMs = await open();
      // Until the title and the text of the post are there, not until all is quiet.
      const weight = loaded();
      await page.goto("about:blank");
      again();
      const againMs = await open();
      const { requests, bytes, cached } = loaded();
      found.admin = { firstMs, againMs, ...weight, again: { requests, bytes, cached } };
      await context.close();
    }
    return found;
  } finally {
    await browser.close();
    slow?.close();
  }
}
