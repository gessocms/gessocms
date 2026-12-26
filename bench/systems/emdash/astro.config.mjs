import node from "@astrojs/node";
import react from "@astrojs/react";
import { defineConfig, memoryCache } from "astro/config";
import emdash, { local } from "emdash/astro";
import { sqlite } from "emdash/db";

export default defineConfig({
  site: "http://localhost:4907",
  output: "server",
  adapter: node({ mode: "standalone" }),
  telemetry: false,
  // Keeps finished pages in memory. EmDash removes those a change belongs to.
  cache: { provider: memoryCache() },
  integrations: [
    react(),
    emdash({
      database: sqlite({ url: "file:./data/data.db" }),
      storage: local({ directory: "./data/uploads", baseUrl: "/_emdash/api/media/file" }),
    }),
  ],
});
