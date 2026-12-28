import wordpress from "../wordpress/system.mjs";

export default {
  ...wordpress,
  name: "WordPress with the cache of nginx",
  setup_notes: "As WordPress, and nginx keeps the pages for a second. It needs no plugin, and cannot forget one page after a change.",
  port: 4911,
  api: undefined,
  cannot: { api: "its cache keeps pages and no answers of the API: see WordPress" },
  settings: [
    ...wordpress.settings.slice(0, 3),
    "fastcgi_cache of nginx, as the documentation of WordPress shows it, with a second and not an hour: nothing tells it about a change",
    "an old page goes out while a new one is made (fastcgi_cache_use_stale updating, fastcgi_cache_background_update)",
  ],
};
