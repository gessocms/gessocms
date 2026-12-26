const { factories } = require("@strapi/strapi");

// Everybody may read posts.
const open = { auth: false };
module.exports = factories.createCoreRouter("api::post.post", { config: { find: open, findOne: open } });
