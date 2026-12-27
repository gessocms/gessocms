// node --test lib/
import assert from "node:assert/strict";
import { Resolver } from "node:dns/promises";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { listen } from "./lookups.mjs";

test("a name that is asked for is written down, and the answer is no at once", async () => {
  const heard = [];
  const ear = await listen(0, "127.0.0.1", (name) => heard.push(name));
  try {
    const resolver = new Resolver({ timeout: 5000, tries: 1 });
    resolver.setServers([`127.0.0.1:${ear.address().port}`]);
    const from = performance.now();
    await assert.rejects(resolver.resolve4("Registry.Example.org"), { code: "ENOTFOUND" });
    await assert.rejects(resolver.resolve6("cdn.example.org"), { code: "ENOTFOUND" });
    assert.ok(performance.now() - from < 1000);
    assert.deepEqual(heard, ["registry.example.org", "cdn.example.org"]);
  } finally {
    ear.close();
  }
});

test("a name that a system is known to look up fails without a wait", () => {
  const systems = new URL("../systems/", import.meta.url);
  const named = (id) => /extra_hosts: \[(.*)\]/.exec(readFileSync(new URL(`${id}/compose.yml`, systems), "utf8"))?.[1] ?? "";
  assert.match(named("directus"), /"registry\.npmjs\.org:127\.0\.0\.1"/);
  assert.match(named("wordpress"), /"api\.wordpress\.org:127\.0\.0\.1"/);
  // Those that need the settings of WordPress take them from there.
  for (const id of readdirSync(systems).filter((id) => id.startsWith("wordpress-"))) {
    assert.match(readFileSync(new URL(`${id}/compose.yml`, systems), "utf8"), /php:\n\s+extends: \{ file: \.\.\/wordpress\/compose\.yml, service: php \}/);
  }
});
