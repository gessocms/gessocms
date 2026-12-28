// Gesso as a program on this computer, to try the benchmark without Docker.
// Nothing limits its memory or cores here, and the load comes from the same
// cores. Do not compare these numbers with those of containers.
import { execFile, execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

/** `more` are further arguments of the program. */
export function asProgram(binary, port, { data = mkdtempSync(`${process.env.BENCH_TMP ?? tmpdir()}/gesso-bench-`), more = [] } = {}) {
  const url = `http://localhost:${port}`;
  let child;
  const start = () => {
    child = spawn(binary, ["--addr", `127.0.0.1:${port}`, "--data-dir", data, "--origin", url, ...more], {
      stdio: "ignore",
      env: {
        ...process.env,
        GESSO_SETUP_TOKEN: "only-for-this-benchmark",
        ...Object.fromEntries(["", "SITE_", "PUBLIC_"].flatMap((kind) =>
          ["BURST", "REFILL"].map((what) => [`GESSO_${kind}RATE_LIMIT_${what}`, "1000000"]))),
      },
    });
  };
  const stop = () => new Promise((resolve) => {
    if (!child || child.exitCode !== null || child.signalCode !== null) return resolve();
    child.once("exit", resolve);
    child.kill("SIGTERM");
  });
  process.once("exit", () => child?.kill("SIGKILL"));
  return {
    url,
    start,
    stop,
    resume: start,
    async remove() {
      await stop();
      rmSync(data, { recursive: true, force: true });
    },
    async usage() {
      const [rss, time] = execFileSync("ps", ["-o", "rss=,time=", "-p", String(child.pid)], { encoding: "utf8" }).trim().split(/\s+/);
      const seconds = time.split(/[-:]/).reduce((sum, part) => sum * 60 + Number(part), 0);
      return { memory: Number(rss) * 1024, cpuMs: seconds * 1000 };
    },
    async load(options) {
      const script = fileURLToPath(new URL("load.mjs", import.meta.url));
      const running = promisify(execFile)(process.execPath, [script]);
      running.child.stdin.end(JSON.stringify({ host: "127.0.0.1", port, name: `localhost:${port}`, ...options }));
      const { stdout } = await running;
      return JSON.parse(stdout);
    },
    describe: () => ({ program: execFileSync(binary, ["--version"], { encoding: "utf8" }).trim() }),
  };
}
