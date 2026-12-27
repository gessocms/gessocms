import wordpress from "../wordpress/system.mjs";

export default {
  ...wordpress,
  name: "WordPress with MariaDB",
  version: wordpress.version.replace("MySQL 8.4.13", "MariaDB 10.11.18"),
  setup_notes: "As WordPress, with the other database that it names.",
  port: 4910,
};
