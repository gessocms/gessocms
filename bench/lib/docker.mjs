// A system in containers. Only this file knows about Docker.
import { execFile, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import http from "node:http";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const here = fileURLToPath(new URL(".", import.meta.url));
// The same image as in the compose files that need Node.
export const NODE = "node:24.24.0-bookworm-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202";

const docker = (args, quiet = true) =>
  execFileSync("docker", args, { encoding: "utf8", stdio: ["ignore", quiet ? "pipe" : "inherit", "inherit"], maxBuffer: 1 << 26 });
// While the load runs, this program may have something else to do.
const later = async (args, input) => {
  const running = promisify(execFile)("docker", args, { maxBuffer: 1 << 26 });
  running.child.stdin.on("error", () => {});
  running.child.stdin.end(input);
  return (await running).stdout;
};

/** `built` takes the images that are here, and builds and loads none. */
export function inContainers(id, system, { built = false } = {}) {
  const never = built ? ["--pull", "never"] : [];
  const compose = ["compose", "-f", fileURLToPath(new URL(`../systems/${id}/compose.yml`, import.meta.url))];
  const ids = () => docker([...compose, "ps", "-q"]).trim().split("\n");
  // Asked often while the load runs, and the same from one start to the next.
  let running = null;
  const shells = {};
  const forget = () => {
    running = null;
    for (const name of Object.keys(shells)) {
      shells[name].child.stdin.end();
      delete shells[name];
    }
  };
  /** A shell in a container. It says how each command ended, in the order they came. */
  function open(words) {
    const child = spawn("docker", [...compose, ...words], { stdio: ["pipe", "pipe", "inherit"] });
    const waiting = [];
    let text = "";
    child.stdout.on("data", (part) => {
      const lines = (text += part).split("\n");
      text = lines.pop();
      for (const line of lines) {
        const code = /^bench-ended (\d+)$/.exec(line)?.[1];
        if (code === undefined) continue;
        const { resolve, reject, command } = waiting.shift();
        if (code === "0") resolve();
        else reject(new Error(`${command} ended with ${code}`));
      }
    });
    child.stdin.on("error", () => {});
    child.once("exit", () => waiting.splice(0).forEach(({ reject, command }) => reject(new Error(`${command}: the shell has ended`))));
    return {
      child,
      order: (command) => new Promise((resolve, reject) => {
        waiting.push({ resolve, reject, command });
        child.stdin.write(`( ${command} ) </dev/null; echo "bench-ended $?"\n`);
      }),
    };
  }
  return {
    url: `http://localhost:${system.port}`,
    start: () => docker([...compose, "up", ...(built ? ["--no-build", ...never] : ["--build"]), "--detach", "--wait"], false),
    stop: () => (forget(), docker([...compose, "stop"], false)),
    resume: () => (forget(), docker([...compose, "start"], false)),
    remove: () => (forget(), docker([...compose, "down", "--volumes", "--timeout", "5"], false)),
    alive() {
      const gone = docker([...compose, "ps", "--all", "--status", "exited", "--format", "{{.Service}}"]).trim();
      if (gone) throw new Error(`${gone} has ended:\n${docker([...compose, "logs", "--no-log-prefix", "--tail", "20", ...gone.split("\n")])}`);
    },
    exec: (service, ...command) => docker([...compose, "exec", "--no-TTY", service, ...command]),
    /**
     * A command in a shell that stays open, for what is measured: `exec` takes a fifth
     * of a second to get into the container, which is no work of the system.
     */
    order(service, command) {
      const shell = (shells[service] ??= open(["exec", "--no-TTY", service, "sh"]));
      return shell.order(command);
    },
    /** A command in a new container, for tools that only the setup needs. */
    run: (service, ...command) => docker([...compose, "run", ...never, "--rm", "--no-TTY", service, ...command]),
    /**
     * What the system looks up from now on. Without this it waits five seconds for
     * each name, see lookups.mjs. The function that comes back ends it and gives the names.
     */
    watch() {
      const alone = ids().filter((c) => docker(["inspect", "--format", "{{.HostConfig.Dns}}", c]).trim() === "[127.0.0.1]");
      const ears = alone.map((c) => docker(["run", ...never, "--detach", "--network", `container:${c}`, "--volume", `${here}:/bench:ro`, NODE, "node", "/bench/lookups.mjs"]).trim());
      return () => {
        try {
          const heard = ears.flatMap((c) => docker(["logs", c]).trim().split("\n")).filter(Boolean).map((line) => line.split(" ")[1]);
          return [...new Set(heard)].sort();
        } finally {
          docker(["rm", "--force", ...ears]);
        }
      };
    },
    logs: (service) => docker([...compose, "logs", "--no-log-prefix", service]),
    /**
     * Memory of the programs, which is what they hold themselves, share between
     * them and need in the kernel, and processor time. Files the kernel keeps in
     * memory because there is room are not in it: systems with a database have
     * many of them, and would look worse than they are. "withFiles" is what
     * `docker stats` shows.
     */
    async usage() {
      running ??= docker([...compose, "ps", "--format", "{{.Service}} {{.ID}}"]).trim().split("\n").sort().map((line) => line.split(" "));
      const all = await Promise.all(running.map(([, container]) => engine(`/containers/${container}/stats?stream=false&one-shot=true`)));
      const own = ({ usage, stats: s }) => usage - s.file + s.shmem - s.slab_reclaimable;
      const sum = (what) => all.reduce((total, s) => total + what(s), 0);
      const memory = (s) => own(s.memory_stats);
      const cpuMs = (s) => s.cpu_stats.cpu_usage.total_usage / 1e6;
      return {
        memory: sum(memory),
        withFiles: sum((s) => s.memory_stats.usage - s.memory_stats.stats.inactive_file),
        cpuMs: sum(cpuMs),
        // How much of it is the database is a question that everybody asks.
        parts: Object.fromEntries(all.map((s, i) => [running[i][0], { memory: memory(s), cpuMs: cpuMs(s) }])),
      };
    },
    /** From a container in the same network, on two other cores. */
    async load(options) {
      const out = await later(["run", ...never, "--rm", "--interactive", "--network", `bench-${id}_default`, "--cpuset-cpus", "2,3", "--volume", `${here}:/bench:ro`,
        NODE, "node", "/bench/load.mjs"], JSON.stringify({ ...system.service, name: `localhost:${system.port}`, ...options }));
      return JSON.parse(out);
    },
    describe: () => ({
      docker: docker(["version", "--format", "{{.Server.Version}}"]).trim(),
      // On a Mac and on Windows, Docker runs in a virtual machine.
      engine: docker(["info", "--format", "{{.OperatingSystem}}, Linux {{.KernelVersion}}, {{.NCPU}} cores, {{.MemTotal}} bytes of memory"]).trim(),
      images: ids().map((c) => docker(["inspect", "--format", "{{.Config.Image}} {{.Image}}", c]).trim()),
    }),
  };
}

// Has Python, and the Dockerfile of Gesso builds with it, so it is there.
const PYTHON = "rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85";

/**
 * What a save costs Gesso on the drive of this Linux: scripts/save-speed.py beside the
 * program of the image, with the limits that all systems have. The data lies in a volume,
 * as that of an installation does, and not in the layers of a container.
 */
export function saveSpeed({ built, rounds, posts }) {
  const never = built ? ["--pull", "never"] : [];
  const folder = mkdtempSync(fileURLToPath(new URL("../out/save-", import.meta.url)));
  const container = docker(["create", ...never, "bench/gesso:local"]).trim();
  try {
    docker(["cp", `${container}:/gesso`, `${folder}/gesso`]);
    docker(["run", ...never, "--rm", "--network", "none", "--cpuset-cpus", "0,1", "--memory", "2g", "--memory-swap", "2g",
      "--volume", `${fileURLToPath(new URL("../../scripts", import.meta.url))}:/scripts:ro`, "--volume", `${folder}:/bench`, "--volume", "/data",
      "--env", "TMPDIR=/data", "--env", "PYTHONDONTWRITEBYTECODE=1", PYTHON,
      "python3", "/scripts/save-speed.py", "/bench/gesso", "--rounds", String(rounds), "--posts", String(posts), "--json", "/bench/save.json"], false);
    return JSON.parse(readFileSync(`${folder}/save.json`, "utf8"));
  } finally {
    docker(["rm", "--volumes", container]);
    rmSync(folder, { recursive: true, force: true });
  }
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
