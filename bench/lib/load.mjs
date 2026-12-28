// The load generator. Runs beside a system, on processor cores of its own.
//
//   node load.mjs '{"host":"web","port":80,"name":"localhost","paths":["/"],
//                   "seconds":10,"connections":32,"rate":200}'
//
// Or the same on standard input: thousands of paths are too long for a command.
//
// "ask" adds lines to each request, by path: {"/": "If-None-Match: \"a\""}.
//
// With a rate, requests start when they are due, whether or not earlier ones are
// done, and the time counts from when they were due. A system that stalls cannot
// hide it that way. Without a rate, each connection asks again as soon as it has
// an answer, which shows the most a system can do. "threads" shares that work.
//
// Only good answers count as answers per second: refusing is quick.
import { readFileSync } from "node:fs";
import net from "node:net";
import { performance } from "node:perf_hooks";
import { fileURLToPath, pathToFileURL } from "node:url";
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

const END = Buffer.from("\r\n\r\n");
const LAST = Buffer.from("0\r\n\r\n");

class Connection {
  constructor(options, done) {
    this.options = options;
    this.done = done;
    this.askedAgain = 0;
    this.opened = new Promise((resolve) => (this.ready = resolve));
    this.open();
  }

  open() {
    this.parts = [];
    this.size = 0;
    this.need = null;
    this.busy = null;
    // Open, with nothing on the way: the server may have closed it by now.
    this.unused = false;
    const socket = net.connect({ host: this.options.host, port: this.options.port, noDelay: true });
    this.socket = socket;
    socket.on("connect", () => {
      if (this.socket === socket && !this.busy) this.unused = true;
      this.ready();
    });
    socket.on("data", (chunk) => this.socket === socket && this.read(chunk));
    socket.on("error", () => {});
    socket.on("close", () => {
      this.ready();
      if (this.closed || this.socket !== socket) return;
      const lost = this.busy;
      // A server may close a connection that nobody uses at any time, also in the
      // moment in which it is asked, and whether or not it ever answered on it. A
      // browser asks again then, on a new connection, and so does this. The clock goes
      // on. When a new connection ends without an answer too, that is a failure.
      const again = lost?.onUnused && this.size === 0;
      this.open();
      if (again) {
        this.askedAgain++;
        this.send(lost.path, lost.due);
      }
      else if (lost) this.done(this, { ...lost, status: 0, bytes: 0 });
    });
  }

  send(path, due) {
    this.busy = { due, path, onUnused: this.unused };
    this.unused = false;
    const more = this.options.ask?.[path];
    this.socket.write(`GET ${path} HTTP/1.1\r\nHost: ${this.options.name}\r\nAccept: text/html,application/json;q=0.9,*/*;q=0.8\r\nAccept-Encoding: gzip\r\nUser-Agent: bench\r\n${more ? `${more}\r\n` : ""}\r\n`);
  }

  read(chunk) {
    if (!this.busy) return;
    this.parts.push(chunk);
    this.size += chunk.length;
    if (this.need === null) {
      const all = this.parts.length === 1 ? chunk : Buffer.concat(this.parts);
      this.parts = [all];
      const head = all.indexOf(END);
      if (head < 0) return;
      const lines = all.toString("latin1", 0, head).toLowerCase();
      this.status = Number(lines.slice(9, 12));
      const length = /\r\ncontent-length: *(\d+)/.exec(lines);
      if (length) this.need = head + 4 + Number(length[1]);
      else if (/\r\ntransfer-encoding: *chunked/.test(lines)) this.need = Infinity;
      else this.need = head + 4;
      this.closing = lines.includes("\r\nconnection: close");
    }
    if (this.need === Infinity) {
      // Nothing is asked before the answer is complete, so the end of the last
      // chunk is the end of what has arrived.
      const tail = this.parts.length > 1 ? Buffer.concat(this.parts.slice(-2)) : this.parts[0];
      if (!tail.subarray(-LAST.length).equals(LAST)) return;
    } else if (this.size < this.need) return;
    const { due } = this.busy;
    const result = { due, status: this.status, bytes: this.size };
    this.busy = null;
    this.parts = [];
    this.size = 0;
    this.need = null;
    this.unused = true;
    if (this.closing) {
      const old = this.socket;
      this.open();
      old.destroy();
    }
    this.done(this, result);
  }

  close() {
    this.closed = true;
    this.socket.destroy();
  }
}

export function percentile(sorted, p) {
  if (!sorted.length) return null;
  return sorted[Math.min(sorted.length - 1, Math.ceil((p / 100) * sorted.length) - 1)];
}

const good = (status) => status === 200 || status === 304;

/** One thread of the load: every time, and what came back. */
async function part(options) {
  const { paths, seconds, connections, rate, first } = options;
  const times = [];
  const statuses = {};
  let bytes = 0;
  let next = first;
  let sent = 0;
  let answered = 0;
  let running = true;
  const free = [];
  const waiting = [];
  const path = () => paths[next++ % paths.length];
  const done = (connection, result) => {
    times.push(performance.now() - result.due);
    bytes += result.bytes;
    statuses[result.status] = (statuses[result.status] ?? 0) + 1;
    if (running && good(result.status)) answered++;
    if (rate) {
      const due = waiting.shift();
      if (due !== undefined) connection.send(path(), due);
      else free.push(connection);
    } else if (running) {
      sent++;
      connection.send(path(), performance.now());
    }
  };
  const all = Array.from({ length: connections }, () => new Connection(options, done));
  await Promise.all(all.map((connection) => connection.opened));
  const before = performance.eventLoopUtilization();
  const start = performance.now();
  const until = start + seconds * 1000;
  if (rate) {
    free.push(...all);
    await new Promise((resolve) => {
      const step = 1000 / rate;
      const timer = setInterval(() => {
        const now = performance.now();
        for (; start + sent * step <= now && start + sent * step < until; sent++) {
          const connection = free.pop();
          if (connection) connection.send(path(), start + sent * step);
          else waiting.push(start + sent * step);
        }
        if (now >= until) {
          clearInterval(timer);
          resolve();
        }
      }, 1);
    });
  } else {
    for (const connection of all) {
      sent++;
      connection.send(path(), start);
    }
    await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
  }
  running = false;
  const busy = performance.eventLoopUtilization(before).utilization;
  // What was asked in time may still be answered.
  const patience = performance.now() + 5000;
  while (times.length < sent && performance.now() < patience) await new Promise((r) => setTimeout(r, 20));
  for (const connection of all) connection.close();
  return { times: Float64Array.from(times), statuses, bytes, sent, answered, busy, askedAgain: all.reduce((n, c) => n + c.askedAgain, 0) };
}

export async function load({ connections = 32, rate = null, threads = 1, ...options }) {
  const { paths, seconds } = options;
  const share = (n) => ({ ...options, connections: Math.ceil(connections / threads), rate: rate && rate / threads, first: Math.floor((n * paths.length) / threads) });
  const parts = threads === 1 ? [await part(share(0))] : await Promise.all(Array.from({ length: threads }, (_, n) =>
    new Promise((resolve, reject) => {
      new Worker(fileURLToPath(import.meta.url), { workerData: { load: share(n) } }).once("message", resolve).once("error", reject);
    })));
  const sum = (what) => parts.reduce((total, p) => total + what(p), 0);
  const sent = sum((p) => p.sent);
  const count = sum((p) => p.times.length);
  const times = new Float64Array(count);
  parts.reduce((at, p) => (times.set(p.times, at), at + p.times.length), 0);
  times.sort();
  const statuses = {};
  for (const p of parts) for (const [status, n] of Object.entries(p.statuses)) statuses[status] = (statuses[status] ?? 0) + n;
  const round = (value) => (value === null ? null : Number(value.toFixed(3)));
  return {
    rate,
    connections,
    threads,
    seconds,
    sent,
    perSecond: Math.round(sum((p) => p.answered) / seconds),
    p50: round(percentile(times, 50)),
    p95: round(percentile(times, 95)),
    p99: round(percentile(times, 99)),
    max: round(times.at(-1) ?? null),
    bytesPerAnswer: Math.round(sum((p) => p.bytes) / Math.max(1, count)),
    failed: sent - count + Object.entries(statuses).reduce((total, [status, n]) => total + (good(Number(status)) ? 0 : n), 0),
    statuses,
    // Connections that the server had closed while nobody used them.
    askedAgain: sum((p) => p.askedAgain),
    // Above 0.8 the generator is the limit, and the system could do more.
    generatorBusy: Number(Math.max(...parts.map((p) => p.busy)).toFixed(2)),
  };
}

if (!isMainThread && workerData?.load) {
  parentPort.postMessage(await part(workerData.load));
} else if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(JSON.stringify(await load(JSON.parse(process.argv[2] ?? readFileSync(0, "utf8")))));
}
