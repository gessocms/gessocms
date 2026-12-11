import type { Node } from '../state/types';

export interface CanvasPreview {
  root: Node;
  marks: string[];
}

let current: CanvasPreview | null = null;
let generation = 0;
const listeners = new Set<() => void>();

export function getPreview(): CanvasPreview | null {
  return current;
}

export function previewGeneration(): number {
  return generation;
}

export function setCanvasPreview(next: CanvasPreview | null): void {
  current = next;
  generation += 1;
  listeners.forEach((fn) => fn());
}

export function subscribePreview(fn: () => void): () => void {
  listeners.add(fn);
  return () => listeners.delete(fn);
}
