// Serves the static landing page in ./public.
// www.gessocms.com is redirected (301) to the apex, keeping path and query.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.hostname === "www.gessocms.com") {
      url.hostname = "gessocms.com";
      url.protocol = "https:";
      return Response.redirect(url.toString(), 301);
    }
    return env.ASSETS.fetch(request);
  },
};
