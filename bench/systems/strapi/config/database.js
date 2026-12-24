module.exports = ({ env }) => ({
  connection: {
    client: "postgres",
    connection: { host: env("DATABASE_HOST"), port: 5432, database: "bench", user: "bench", password: "bench", ssl: false },
    pool: { min: 2, max: 10 },
  },
});
