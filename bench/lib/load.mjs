// The load generator. Runs beside a system, on processor cores of its own.
//
//   node load.mjs '{"host":"web","port":80,"name":"localhost","paths":["/"],
//                   "seconds":10,"connections":32,"rate":200}'
//
// "ask" adds lines to each request, by path: {"/": "If-None-Match: \"a\""}.
//
// With a rate, requests start when they are due, whether or not earlier ones are
// done, and the time counts from when they were due. A system that stalls cannot
// hide it that way. Without a rate, each connection asks again as soon as it has
// an answer, which shows the most a system can do.
import net from "node:net";
import { performance } from "node:perf_hooks";
import { pathToFileURL } from "node:url";

const END = Buffer.from("\r\n\r\n");
const LAST = Buffer.from("0\r\n\r\n");

class Connection {
  constructor(options, done) {
    this.options = options;
    this.done = done;
    this.open();
  }

  open() {
    this.parts = [];
    this.size = 0;
    this.need = null;
    this.busy = null;
    this.socket = net.connect({ host: this.options.host, port: this.options.port, noDelay: true });
    this.socket.on("data", (chunk) => this.read(chunk));
    this.socket.on("error", () => {});
    this.socket.on("close", () => {
      const lost = this.busy;
      if (this.closed) return;
      this.open();
      if (lost) this.done(this, { ...lost, status: 0, bytes: 0 });
    });
  }

  send(path, due) {
    this.busy = { due };
    const more = this.options.ask?.[path];
    this.socket.write(`GET ${path} HTTP/1.1\r\nHost: ${this.options.name}\r\nAccept-Encoding: gzip\r\nUser-Agent: bench\r\n${more ? `${more}\r\n` : ""}\r\n`);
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
    if (this.closing) this.socket.end();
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

export async function load(options) {
  const { paths, seconds, connections = 32, rate = null } = options;
  const times = [];
  const statuses = {};
  let bytes = 0;
  let next = 0;
  let sent = 0;
  let running = true;
  const free = [];
  const waiting = [];
  const path = () => paths[next++ % paths.length];
  const done = (connection, result) => {
    times.push(performance.now() - result.due);
    bytes += result.bytes;
    statuses[result.status] = (statuses[result.status] ?? 0) + 1;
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
  const inTime = times.length;
  const busy = performance.eventLoopUtilization(before).utilization;
  // What was asked in time may still be answered.
  const patience = performance.now() + 5000;
  while (times.length < sent && performance.now() < patience) await new Promise((r) => setTimeout(r, 20));
  for (const connection of all) connection.close();
  const unanswered = sent - times.length;
  times.sort((a, b) => a - b);
  const round = (value) => (value === null ? null : Number(value.toFixed(3)));
  return {
    rate,
    connections,
    seconds,
    sent,
    perSecond: Math.round(inTime / seconds),
    p50: round(percentile(times, 50)),
    p95: round(percentile(times, 95)),
    p99: round(percentile(times, 99)),
    max: round(times.at(-1) ?? null),
    bytesPerAnswer: Math.round(bytes / Math.max(1, times.length)),
    failed: unanswered + Object.entries(statuses).reduce((sum, [status, n]) => sum + (["200", "304"].includes(status) ? 0 : n), 0),
    statuses,
    // Above 0.8 the generator is the limit, and the system could do more.
    generatorBusy: Number(busy.toFixed(2)),
  };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(JSON.stringify(await load(JSON.parse(process.argv[2]))));
}
