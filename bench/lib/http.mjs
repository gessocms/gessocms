export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Ask, and fail loudly with what the server said. JSON in, JSON or text out. */
export async function ask(url, { method, body, headers = {}, raw } = {}) {
  const answer = await fetch(url, {
    method: method ?? (body === undefined && raw === undefined ? "GET" : "POST"),
    headers: { ...(body === undefined ? {} : { "content-type": "application/json" }), ...headers },
    body: body === undefined ? raw : JSON.stringify(body),
    redirect: "manual",
    signal: AbortSignal.timeout(120_000),
  });
  const text = await answer.text();
  if (!answer.ok) throw new Error(`${method ?? ""} ${url}: ${answer.status} ${text.slice(0, 500)}`);
  const type = answer.headers.get("content-type") ?? "";
  return { status: answer.status, headers: answer.headers, text, json: type.includes("json") && text ? JSON.parse(text) : null };
}

/** Milliseconds until `good` says yes to an answer of `url`. */
export async function until(url, good = () => true, { every = 20, limit = 180_000 } = {}) {
  const start = performance.now();
  let last = "no answer";
  while (performance.now() - start < limit) {
    try {
      const answer = await fetch(url, { redirect: "manual", signal: AbortSignal.timeout(10_000) });
      const text = await answer.text();
      if (answer.status === 200 && good(text)) return performance.now() - start;
      last = `${answer.status} ${text.slice(0, 200)}`;
    } catch (error) {
      last = String(error.cause ?? error);
    }
    await sleep(every);
  }
  throw new Error(`${url} was not ready after ${limit / 1000} s: ${last}`);
}

/** Do `work` for all, a few at a time. */
export async function each(all, atOnce, work) {
  const queue = [...all];
  await Promise.all(Array.from({ length: atOnce }, async () => {
    while (queue.length) await work(queue.shift());
  }));
}
