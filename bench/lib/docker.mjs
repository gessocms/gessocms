// A system in containers. Only this file knows about Docker.
import { execFileSync } from "node:child_process";
import http from "node:http";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
// The same image as in the compose files that need Node.
export const NODE = "node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202";

const docker = (args, quiet = true) =>
  execFileSync("docker", args, { encoding: "utf8", stdio: ["ignore", quiet ? "pipe" : "inherit", "inherit"], maxBuffer: 1 << 26 });

export function inContainers(id, system) {
  const compose = ["compose", "-f", fileURLToPath(new URL(`../systems/${id}/compose.yml`, import.meta.url))];
  const ids = () => docker([...compose, "ps", "-q"]).trim().split("\n");
  return {
    url: `http://localhost:${system.port}`,
    start: () => docker([...compose, "up", "--build", "--detach", "--wait"], false),
    stop: () => docker([...compose, "stop"], false),
    resume: () => docker([...compose, "start"], false),
    remove: () => docker([...compose, "down", "--volumes", "--timeout", "5"], false),
    exec: (service, ...command) => docker([...compose, "exec", "--no-TTY", service, ...command]),
    /** A command in a new container, for tools that only the setup needs. */
    run: (service, ...command) => docker([...compose, "run", "--rm", "--no-TTY", service, ...command]),
    logs: (service) => docker([...compose, "logs", "--no-log-prefix", service]),
    /** Memory without the file cache the kernel could drop, and processor time. */
    async usage() {
      const all = await Promise.all(ids().map((container) => engine(`/containers/${container}/stats?stream=false&one-shot=true`)));
      const memory = (s) => s.memory_stats.usage - (s.memory_stats.stats?.inactive_file ?? 0);
      return {
        memory: all.reduce((sum, s) => sum + memory(s), 0),
        cpuMs: all.reduce((sum, s) => sum + s.cpu_stats.cpu_usage.total_usage / 1e6, 0),
      };
    },
    /** From a container in the same network, on two other cores. */
    load(options) {
      const out = docker(["run", "--rm", "--network", `bench-${id}_default`, "--cpuset-cpus", "2,3", "--volume", `${here}:/bench:ro`,
        NODE, "node", "/bench/load.mjs", JSON.stringify({ ...system.service, name: `localhost:${system.port}`, ...options })]);
      return JSON.parse(out);
    },
    describe: () => ({
      docker: docker(["version", "--format", "{{.Server.Version}}"]).trim(),
      images: ids().map((c) => docker(["inspect", "--format", "{{.Config.Image}} {{.Image}}", c]).trim()),
    }),
  };
}

function engine(path) {
  const host = docker(["context", "inspect", "--format", "{{.Endpoints.docker.Host}}"]).trim();
  if (!host.startsWith("unix://")) throw new Error(`the Docker engine has to be local, not ${host}`);
  return new Promise((resolve, reject) => {
    http.get({ socketPath: host.slice("unix://".length), path }, (answer) => {
      let text = "";
      answer.on("data", (part) => (text += part));
      answer.on("end", () => (answer.statusCode === 200 ? resolve(JSON.parse(text)) : reject(new Error(text))));
    }).on("error", reject);
  });
}
