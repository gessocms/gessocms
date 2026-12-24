module.exports = ({ env }) => ({
  host: "0.0.0.0",
  port: 1337,
  url: "http://localhost:4904",
  app: { keys: env.array("APP_KEYS") },
});
