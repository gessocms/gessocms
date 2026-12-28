import wordpress from "../wordpress/system.mjs";

export default {
  ...wordpress,
  name: "WordPress with the cache of nginx",
  setup_notes: "As WordPress, and nginx keeps the pages. A change makes the page of the post and the list anew, with a few lines of our own.",
  port: 4911,
  api: undefined,
  cannot: { api: "its cache keeps pages and no answers of the API: see WordPress" },
  settings: [
    ...wordpress.settings.slice(0, 3),
    "fastcgi_cache of nginx, as the documentation of WordPress shows it, for an hour",
    "our refresh.php tells it about a change, as the plugin Nginx Helper would",
    "384 MB of the 2 GB for nginx and 896 for PHP, and not 128 and 1,152: the kernel keeps the files of the cache",
    "an old page goes out while a new one is made (fastcgi_cache_use_stale updating, fastcgi_cache_background_update)",
  ],
};
