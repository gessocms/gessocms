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

/** The line can never be too fast. A busy computer can be late, so of some tries one has to be in time. */
function inTime(tries, least, most, what) {
  assert.ok(tries.every((ms) => ms >= least), `${what} took ${tries}, at least ${least}`);
  assert.ok(tries.some((ms) => ms < most), `${what} took ${tries}, one of them under ${most}`);
}

test("a new connection takes two round trips to the first answer, and one after that", async () => {
  const [first, next] = [[], []];
  for (let i = 0; i < 6; i++) {
    await through({ roundTripMs: 40, mbitPerSecond: 20 }, async (ask) => {
      first.push((await ask(1)).ms);
      next.push((await ask(1)).ms);
    });
  }
  inTime(first, 79, 130, "the first");
  inTime(next, 39, 75, "the next");
});

test("all connections share the line, and nothing is lost", async () => {
  const took = [];
  for (let i = 0; i < 3; i++) {
    await through({ roundTripMs: 0, mbitPerSecond: 20 }, async (ask) => {
      const from = performance.now();
      const all = await Promise.all([250_000, 250_000, 250_000].map(ask));
      took.push(performance.now() - from);
      assert.deepEqual(all.map((a) => a.bytes), [250_000, 250_000, 250_000]);
    });
  }
  // 750,000 bytes are 6 Mbit.
  inTime(took, 300, 420, "all");
});
