import assert from "node:assert/strict";
import { test } from "node:test";
import { containerRequest, ROBOTS_TXT, visitorHeaders } from "./forward.ts";

test("robots.txt disallows all", () => {
  assert.equal(ROBOTS_TXT, "User-agent: *\nDisallow: /\n");
});

test("X-Forwarded-For is only CF-Connecting-IP", () => {
  const headers = visitorHeaders(
    new Headers({
      Host: "playground.gessocms.com",
      "X-Forwarded-For": "1.2.3.4, 10.0.0.1",
      "CF-Connecting-IP": "9.9.9.9",
    }),
  );
  assert.equal(headers.get("X-Forwarded-For"), "9.9.9.9");
  assert.equal(headers.get("Host"), "playground.gessocms.com");
});

test("a missing connecting IP still drops X-Forwarded-For", () => {
  const headers = visitorHeaders(
    new Headers({ Host: "playground.gessocms.com", "X-Forwarded-For": "1.2.3.4" }),
  );
  assert.equal(headers.get("X-Forwarded-For"), null);
  assert.equal(headers.get("Host"), "playground.gessocms.com");
});

test("the container request keeps the visitor Host", () => {
  const forwarded = containerRequest(
    new Request("https://playground.gessocms.com/demo", {
      method: "GET",
      headers: {
        Host: "playground.gessocms.com",
        "CF-Connecting-IP": "203.0.113.8",
        "X-Forwarded-For": "1.2.3.4",
      },
    }),
  );
  const url = new URL(forwarded.url);
  assert.equal(url.protocol, "http:");
  assert.equal(url.host, "playground.gessocms.com");
  assert.equal(url.pathname, "/demo");
  assert.notEqual(url.hostname, "container");
  assert.equal(forwarded.headers.get("Host"), "playground.gessocms.com");
  assert.equal(forwarded.headers.get("X-Forwarded-For"), "203.0.113.8");
});
