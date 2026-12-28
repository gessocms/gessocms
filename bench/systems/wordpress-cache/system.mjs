import { existsSync } from "node:fs";
import wordpress from "../wordpress/system.mjs";

export default {
  ...wordpress,
  name: "WordPress with a page cache",
  version: `${wordpress.version}, Cache Enabler 1.8.17`,
  setup_notes: "As WordPress, and nginx sends the pages the plugin has written. A change removes the page of the post and the lists.",
  port: 4902,
  // The plugin caches pages, not the API.
  api: undefined,
  cannot: { api: "its cache keeps pages and no answers of the API: see WordPress" },
  settings: [
    ...wordpress.settings.slice(0, 3),
    "Cache Enabler writes finished pages, compressed too, and nginx sends them without PHP",
    "384 MB of the 2 GB for nginx and 896 for PHP, and not 128 and 1,152: the kernel keeps the files of the cache",
    "a change removes the page of the post and the lists (its own setting)",
  ],

  async setup(context) {
    const wp = (...words) => context.run("cli", "wp", ...words);
    await wordpress.setup.call(this, context);
    // From wordpress.org, or from a file that lies here already (run.mjs --files).
    const file = "cache-enabler.1.8.17.zip";
    const here = existsSync(new URL(`../../out/${file}`, import.meta.url));
    if (!here && context.built) throw new Error(`needs the plugin from https://downloads.wordpress.org/plugin/${file}, and --built loads nothing: give its folder with --files`);
    if (here) wp("plugin", "install", `/content/${file}`, "--activate");
    else wp("plugin", "install", "cache-enabler", "--version=1.8.17", "--activate");
    // Write the compressed page too.
    wp("option", "patch", "update", "cache_enabler", "compress_cache", "1");
    wp("cache-enabler", "clear");
  },
};
