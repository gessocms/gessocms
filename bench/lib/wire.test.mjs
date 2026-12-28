// node --test lib/   (a small server of its own, and nothing else)
import assert from "node:assert/strict";
import http from "node:http";
import { test } from "node:test";
import { wire } from "./wire.mjs";

async function through(line, work) {
  const server = http.createServer((req, res) => res.end(Buffer.alloc(Number(req.url.slice(1)), 97)));
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const slow = await wire({ port: server.address().port, host: "127.0.0.1", ...line });
  const agent = new http.Agent({ keepAlive: true, maxSockets: 6 });
  const ask = (size) => new Promise((resolve, reject) => {
    const from = performance.now();
    http.get({ port: slow.port, host: "127.0.0.1", path: `/${size}`, agent }, (res) => {
      let bytes = 0;
      res.on("data", (part) => (bytes += part.length)).on("end", () => resolve({ ms: performance.now() - from, bytes }));
    }).on("error", reject);
  });
  try {
    await work(ask);
  } finally {
    agent.destroy();
    slow.close();
    server.closeAllConnections();
    server.close();
  }
}

test("a new connection takes two round trips to the first answer, and one after that", async () => {
  await through({ roundTripMs: 40, mbitPerSecond: 20 }, async (ask) => {
    const first = await ask(1);
    const next = await ask(1);
    assert.ok(first.ms >= 79 && first.ms < 130, `the first took ${first.ms}`);
    assert.ok(next.ms >= 39 && next.ms < 75, `the next took ${next.ms}`);
  });
});

test("all connections share the line, and nothing is lost", async () => {
  await through({ roundTripMs: 0, mbitPerSecond: 20 }, async (ask) => {
    const from = performance.now();
    const all = await Promise.all([250_000, 250_000, 250_000].map(ask));
    const took = performance.now() - from;
    assert.deepEqual(all.map((a) => a.bytes), [250_000, 250_000, 250_000]);
    // 750,000 bytes are 6 Mbit.
    assert.ok(took >= 300 && took < 420, `took ${took}`);
  });
});
