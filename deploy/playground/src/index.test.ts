import assert from "node:assert/strict";
import { test } from "node:test";
import {
  cookieValue,
  isBot,
  mintCookie,
  readCookie,
  ROBOTS_TXT,
  skipContainer,
} from "./guard.ts";

const SECRET = "sixteen-chars-ok";

test("cookie HMAC covers id.exp and requires three parts", async () => {
  const { id, setCookie } = await mintCookie(SECRET, 1_700_000_000);
  const raw = cookieValue(setCookie)!;
  const parts = raw.split(".");
  assert.equal(parts.length, 3);
  assert.equal(parts[0], id);
  assert.equal(Number(parts[1]), 1_700_000_000 + 2 * 60 * 60);
  assert.equal(await readCookie(raw, SECRET, 1_700_000_000), id);
  assert.equal(await readCookie(`${raw}.extra`, SECRET, 1_700_000_000), null);
  assert.equal(await readCookie(raw, SECRET, Number(parts[1])), null);
  assert.equal(await readCookie(`${parts[0]}.${parts[1]}.dead`, SECRET, 1_700_000_000), null);
  assert.equal(await readCookie(`${parts[0]}.${parts[2]}`, SECRET, 1_700_000_000), null);
});

test("bots and asset paths do not start a sandbox", () => {
  assert.equal(isBot("Mozilla/5.0 (compatible; Googlebot/2.1)"), true);
  assert.equal(isBot("Mozilla/5.0 (Macintosh) Chrome/120"), false);
  assert.equal(skipContainer("/robots.txt"), true);
  assert.equal(skipContainer("/favicon.ico"), true);
  assert.equal(skipContainer("/sitemap.xml"), true);
  assert.equal(skipContainer("/"), false);
  assert.equal(skipContainer("/editor/"), false);
  assert.match(ROBOTS_TXT, /Disallow: \//);
});
