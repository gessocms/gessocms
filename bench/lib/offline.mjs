// For builds that take only what is on this computer.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import os from "node:os";
import { fileURLToPath } from "node:url";

/** A dead address as proxy: a step that Docker has not kept fails, and loads nothing. */
export const NOWHERE = ["http_proxy", "https_proxy", "HTTP_PROXY", "HTTPS_PROXY"].flatMap((name) => ["--build-arg", `${name}=http://127.0.0.1:9`]);

/**
 * From now on Docker is asked without anybody's sign-in to a registry. It is not needed
 * here, and where nobody sits in front of the computer, the question for it never ends.
 */
export function signedOut() {
  const host = execFileSync("docker", ["context", "inspect", "--format", "{{.Endpoints.docker.Host}}"], { encoding: "utf8" }).trim();
  const folder = fileURLToPath(new URL("../out/docker", import.meta.url));
  mkdirSync(folder, { recursive: true });
  writeFileSync(`${folder}/config.json`, JSON.stringify({ cliPluginsExtraDirs: [`${os.homedir()}/.docker/cli-plugins`] }));
  Object.assign(process.env, { DOCKER_HOST: host, DOCKER_CONFIG: folder });
}
