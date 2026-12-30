// node --test lib/   (a browser and two small servers of its own)
import assert from "node:assert/strict";
import http from "node:http";
import { createRequire } from "node:module";
import { test } from "node:test";
import { browse } from "./browser.mjs";

/** The Chromium in BROWSER, or the one that e2e/ uses. Says why there is none. */
async function missing() {
  try {
    const { chromium } = createRequire(new URL("../../e2e/package.json", import.meta.url))("playwright-core");
    await (await chromium.launch({ executablePath: process.env.BROWSER })).close();
    return false;
  } catch (error) {
    if (process.env.BROWSER) throw error;
    return "no Chromium: npm ci in e2e/, or set BROWSER";
  }
}

async function listen(answer) {
  const asked = [];
  const server = http.createServer((req, res) => { asked.push(req.url); answer(req, res); });
  await new Promise((resolve) => server.listen(0, resolve));
  return { asked, port: server.address().port, close: () => { server.closeAllConnections(); server.close(); } };
}

test("the second time files come from the cache, and other hosts are counted and never asked", { skip: await missing() }, async () => {
  const other = await listen((_, res) => res.end());
  const site = await listen((req, res) => {
    const send = (type, cache, body) => res.writeHead(200, { "content-type": type, "cache-control": cache, etag: '"1"' }).end(body);
    if (req.url === "/kept.js") return send("text/javascript", "max-age=31536000, immutable", `/* ${"x".repeat(50_000)} */ document.body.append("text")`);
    // With an icon in it: a whole browser asks for /favicon.ico otherwise, and the small one without windows does not.
    if (req.url !== "/asked.css") return send("text/html", "no-store", `<!doctype html><link rel="icon" href="data:,"><link rel="stylesheet" href="/asked.css"><title>Post</title><input value="Post">
      <img src="http://127.0.0.1:${other.port}/picture.png"><img src="http://pictures.example/a.png"><script src="/kept.js"></script>`);
    if (req.headers["if-none-match"] === '"1"') return res.writeHead(304, { etag: '"1"', "cache-control": "no-cache" }).end();
    return send("text/css", "no-cache", `/* ${"x".repeat(20_000)} */`);
  });
  try {
    const found = await browse(process.env.BROWSER, {
      url: `http://localhost:${site.port}`,
      post: { slug: "post" },
      system: {
        website: { post: (p) => `/${p.slug}`, list: "/" },
        admin: { enter: async () => {}, open: () => "/edit", ready: (page) => [page.getByText("text", { exact: true }), page.locator("input")] },
      },
    });
    const { admin, "website post": seen } = found;
    // Four people came who had nothing yet, and one of them twice.
    assert.equal(site.asked.filter((path) => path === "/kept.js").length, 4);
    assert.equal(site.asked.filter((path) => path === "/asked.css").length, 5);

    assert.equal(admin.requests, 3);
    assert.equal(admin.cached, 0);
    assert.ok(admin.bytes > 70_000, `${admin.bytes}`);
    assert.equal(admin.again.requests, 2);
    assert.equal(admin.again.cached, 1);
    assert.ok(admin.again.bytes < 5_000, `${admin.again.bytes}`);
    assert.equal(seen.requests, 3);

    assert.deepEqual(seen.elsewhere.sort(), ["127.0.0.1", "pictures.example"]);
    assert.deepEqual(other.asked, []);
  } finally {
    site.close();
    other.close();
  }
});

test("over a slow line the system is asked by its own name, and takes longer", { skip: await missing() }, async () => {
  const hosts = new Set();
  const site = await listen((req, res) => {
    hosts.add(req.headers.host);
    // The field is there at once, and its text only after a second question.
    if (req.url === "/text") return res.end("Post");
    return res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><input><script>fetch("/text").then((a) => a.text()).then((t) => { document.querySelector("input").value = t; })</script>`);
  });
  const open = (line) => browse(process.env.BROWSER, {
    url: `http://localhost:${site.port}`, post: {}, pages: false, line,
    system: { website: { post: () => "/", list: "/" }, admin: { enter: async () => {}, open: () => "/edit", ready: (page) => [page.locator("input")] } },
  });
  try {
    const near = await open(null);
    const far = await open({ roundTripMs: 200, mbitPerSecond: 20 });
    // A connection, the page, and the text.
    assert.ok(far.admin.firstMs >= 600, `${far.admin.firstMs}`);
    assert.ok(near.admin.firstMs < 400, `${near.admin.firstMs}`);
    assert.equal(far["website post"], undefined);
    assert.deepEqual([...hosts], [`localhost:${site.port}`]);
  } finally {
    site.close();
  }
});
