// A line of 40 ms and 20 Mbit/s between a browser and a system: everything that a
// connection says waits, in both directions, and all connections share the line.
//
// It is the time of the way that is modelled, not the rest of TCP: a new connection
// takes one round trip before it can ask, and there is no slow start and no loss.
import net from "node:net";

/** One direction. Pieces arrive in the order they came, no faster than the line. */
function direction({ delay, bytesPerMs }) {
  const waiting = [];
  let free = 0;
  let timer = null;
  const deliver = () => {
    timer = null;
    const now = performance.now();
    while (waiting.length && waiting[0].at <= now) waiting.shift().work();
    if (waiting.length) timer = setTimeout(deliver, Math.max(0, waiting[0].at - now));
  };
  return (size, notBefore, work) => {
    const start = Math.max(performance.now(), notBefore, free);
    free = start + size / bytesPerMs;
    const at = free + delay;
    // A connection that is not open yet holds up nobody else.
    let place = waiting.length;
    while (place && waiting[place - 1].at > at) place--;
    waiting.splice(place, 0, { at, work });
    if (place === 0) {
      clearTimeout(timer);
      timer = setTimeout(deliver, Math.max(0, at - performance.now()));
    }
  };
}

const PIECE = 4096;

/** Listens on a free port of this computer and passes everything on to `port`. */
export async function wire({ port, host = "localhost", roundTripMs = 40, mbitPerSecond = 20 }) {
  const line = { delay: roundTripMs / 2, bytesPerMs: (mbitPerSecond * 1e6) / 8 / 1000 };
  const [up, down] = [direction(line), direction(line)];
  const sockets = new Set();
  const server = net.createServer({ noDelay: true, allowHalfOpen: true }, (near) => {
    const open = performance.now() + roundTripMs;
    const far = net.connect({ host, port, noDelay: true, allowHalfOpen: true });
    for (const [from, to, way] of [[near, far, up], [far, near, down]]) {
      sockets.add(from);
      from.on("data", (chunk) => {
        for (let at = 0; at < chunk.length; at += PIECE) {
          const piece = chunk.subarray(at, at + PIECE);
          way(piece.length, way === up ? open : 0, () => to.destroyed || to.write(piece));
        }
      });
      from.on("end", () => way(0, 0, () => to.end()));
      from.on("error", () => to.destroy());
      from.on("close", () => sockets.delete(from));
    }
  });
  await new Promise((resolve, reject) => server.once("error", reject).listen(0, "127.0.0.1", resolve));
  return {
    port: server.address().port,
    close() {
      for (const socket of sockets) socket.destroy();
      server.close();
    },
  };
}
