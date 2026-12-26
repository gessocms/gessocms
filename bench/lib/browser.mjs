// What a page weighs and how long the screen to change a post takes to open, in
// a real browser. Needs playwright-core, which e2e/ has, and a Chromium.
import { createRequire } from "node:module";

export async function browse(executablePath, { system, url, post }) {
  const { chromium } = createRequire(new URL("../../e2e/package.json", import.meta.url))("playwright-core");
  const browser = await chromium.launch({ executablePath });
  const found = {};
  try {
    /** A person who has never been here, or `state`, and what they load. */
    const person = async (storageState) => {
      const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, storageState });
      const elsewhere = new Set();
      // Nothing leaves this computer. What a page wants from others is counted.
      await context.route((to) => to.hostname !== "localhost" && to.protocol.startsWith("http"), (route) => {
        elsewhere.add(new URL(route.request().url()).hostname);
        return route.abort();
      });
      const page = await context.newPage();
      const network = await context.newCDPSession(page);
      await network.send("Network.enable");
      const kinds = {};
      const types = new Map();
      let requests = 0;
      let bytes = 0;
      network.on("Network.responseReceived", ({ requestId, type, response }) => {
        if (response.url.startsWith("http")) types.set(requestId, type);
      });
      network.on("Network.loadingFinished", ({ requestId, encodedDataLength }) => {
        const type = types.get(requestId);
        if (!type) return;
        requests++;
        bytes += encodedDataLength;
        kinds[type] = (kinds[type] ?? 0) + encodedDataLength;
      });
      return { context, page, loaded: () => ({ requests, bytes, kinds: { ...kinds }, elsewhere: [...elsewhere] }) };
    };

    if (system.website) {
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
      const state = await first.context.storageState();
      await first.context.close();

      // Signed in, on a computer that has loaded nothing yet, and then once more.
      const { context, page, loaded } = await person(state);
      const open = async () => {
        const from = performance.now();
        await page.goto(url + system.admin.open(post), { waitUntil: "commit" });
        await Promise.all(system.admin.ready(page, post).map((part) => part.filter({ visible: true }).first().waitFor({ timeout: 60_000 })));
        return Math.round(performance.now() - from);
      };
      const firstMs = await open();
      // Until the title and the text of the post are there, not until all is quiet.
      const weight = loaded();
      await page.goto("about:blank");
      found.admin = { firstMs, againMs: await open(), ...weight };
      await context.close();
    }
    return found;
  } finally {
    await browser.close();
  }
}
