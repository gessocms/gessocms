/** Holds inline edits until assets/edit.js installs the real applyTextEdit. */
export function startEditQueue(h: { applyTextEdit?: (id: string, text: string) => void } | undefined): [string, string][] {
  const pending: [string, string][] = [];
  if (h) h.applyTextEdit = (id, text) => pending.push([id, text]);
  return pending;
}

export function finishEditQueue(
  h: { applyTextEdit?: (id: string, text: string) => void } | undefined,
  pending: [string, string][],
  apply: unknown,
): boolean {
  if (typeof apply !== 'function') return false;
  const fn = apply as (id: string, text: string) => void;
  if (h) h.applyTextEdit = fn;
  for (const [id, text] of pending) fn(id, text);
  return true;
}
