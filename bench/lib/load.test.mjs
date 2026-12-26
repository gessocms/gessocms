// node --test lib/   (starts nothing but a small server of its own)
import assert from "node:assert/strict";
import http from "node:http";
import { test } from "node:test";
import { load } from "./load.mjs";

async function against(answer, options, settings = {}) {
  const server = http.createServer(answer);
  Object.assign(server, settings);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    return await load({ host: "127.0.0.1", port, name: "localhost", paths: ["/a", "/b"], seconds: 0.5, connections: 8, ...options });
  } finally {
    server.closeAllConnections();
    server.close();
  }
}
const ok = (_, res) => res.end("fine");

test("a server that closes connections after some answers loses none", async () => {
  const run = await against(ok, {}, { maxRequestsPerSocket: 10 });
  assert.equal(run.failed, 0);
  assert.ok(run.sent > 100);
});

test("a connection closed while nobody asked is no failure", async () => {
  const run = await against(ok, { rate: 20, seconds: 1 }, { keepAliveTimeout: 1, keepAliveTimeoutBuffer: 0 });
  assert.equal(run.failed, 0);
  assert.equal(run.sent, 20);
});

test("a refusal is no answer per second", async () => {
  const run = await against((_, res) => { res.statusCode = 503; res.end(); }, {});
  assert.equal(run.perSecond, 0);
  assert.equal(run.failed, run.sent);
});

test("a stall is in the times of all who came meanwhile", async () => {
  let first = true;
  let free;
  const run = await against(async (_, res) => {
    if (first) { first = false; free = new Promise((r) => setTimeout(r, 300)); }
    await free;
    res.end("late");
  }, { rate: 100 });
  assert.ok(run.p50 > 40, `p50 is ${run.p50}`);
  assert.equal(run.sent, 50);
});

test("threads share the work and the addresses", async () => {
  const seen = new Set();
  const run = await against((req, res) => { seen.add(req.url); res.end("fine"); }, { threads: 2, paths: ["/0", "/1", "/2", "/3"] });
  assert.equal(run.failed, 0);
  assert.equal(seen.size, 4);
  assert.equal(run.threads, 2);
});

test("an answer in pieces counts when it is complete", async () => {
  const run = await against((_, res) => { res.write("one"); setTimeout(() => res.end("two"), 30); }, { rate: 50 });
  assert.equal(run.failed, 0);
  assert.ok(run.p50 >= 29, `p50 is ${run.p50}`);
});
