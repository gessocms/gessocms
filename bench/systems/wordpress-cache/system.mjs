import wordpress from "../wordpress/system.mjs";

export default {
  ...wordpress,
  name: "WordPress with a page cache",
  version: `${wordpress.version}, Cache Enabler 1.8.17`,
  setup_notes: "As WordPress, and nginx sends the pages the plugin has written. A change removes the page of the post and the lists.",
  port: 4902,
  // The plugin caches pages, not the API.
  api: undefined,

  async setup(context) {
    const wp = (...words) => context.run("cli", "wp", ...words);
    await wordpress.setup.call(this, context);
    wp("plugin", "install", "cache-enabler", "--version=1.8.17", "--activate");
    // Write the compressed page too.
    wp("option", "patch", "update", "cache_enabler", "compress_cache", "1");
    wp("cache-enabler", "clear");
  },
};
