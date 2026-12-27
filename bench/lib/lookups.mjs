// Runs beside a system, in its network, and says which names it looks up. There is
// no other computer here to ask, and without this a system waits five seconds for
// each name. The names belong into the `extra_hosts` of its compose file, so that
// it hears "no" at once. It answers "no such name" itself.
import { createSocket } from "node:dgram";
import { pathToFileURL } from "node:url";

/** The name in a question, and the answer that there is none. */
export function answer(question) {
  const labels = [];
  let at = 12;
  while (question[at]) {
    labels.push(question.toString("latin1", at + 1, at + 1 + question[at]));
    at += question[at] + 1;
  }
  const no = Buffer.from(question.subarray(0, at + 5));
  no[2] |= 0x80; // an answer
  no[3] = 0x83; // no such name
  no.fill(0, 6, 12); // and nothing else in it
  return { name: labels.join(".").toLowerCase(), no };
}

export function listen(port, address, heard) {
  const socket = createSocket("udp4");
  socket.on("message", (question, from) => {
    const { name, no } = answer(question);
    heard(name);
    socket.send(no, from.port, from.address);
  });
  return new Promise((resolve, reject) => socket.once("error", reject).bind(port, address, () => resolve(socket)));
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  await listen(53, "127.0.0.1", (name) => console.log(`${new Date().toISOString()} ${name}`));
  process.once("SIGTERM", () => process.exit(0));
}
