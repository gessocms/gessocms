import { useEffect, useMemo, useReducer, useRef } from 'preact/hooks';
import { messageOf } from '../api/message';
import type { MediaItem } from '../media/api';
import { listParams, listRows, type Counts, type ListQuery } from './api';
import type { Choice, Names, Row } from './model';

const BLOCK = 100;
/** Blocks that stay. Scrolling back further than this asks again. */
const KEEP = 20;

/** The blocks to let go of, farthest from the row in view first. */
export function farBlocks(blocks: Iterable<number>, row: number, keep = KEEP, size = BLOCK): number[] {
  const away = (block: number) => Math.abs(block - Math.floor(row / size));
  return [...blocks].sort((a, b) => away(a) - away(b)).slice(keep);
}

/** Move an entry of a list that is held in blocks. Does nothing if a block in between is missing. */
export function shiftIn<T>(blocks: Map<number, T[]>, from: number, to: number, size = BLOCK): boolean {
  const [low, high] = [Math.min(from, to), Math.max(from, to)];
  const places = Array.from({ length: high - low + 1 }, (_, i) => low + i);
  const entries = places.map((at) => blocks.get(Math.floor(at / size))?.[at % size]);
  if (entries.includes(undefined)) return false;
  if (to > from) entries.push(entries.shift());
  else entries.unshift(entries.pop());
  places.forEach((at, i) => (blocks.get(Math.floor(at / size))![at % size] = entries[i]!));
  return true;
}

export interface RowSource {
  /** How many match. Unknown until the first answer. */
  total?: number;
  counts?: Counts;
  error: string;
  /** Nothing to show yet. */
  busy: boolean;
  /** These rows answer the question before this one. Look, but do not choose. */
  stale: boolean;
  row: (index: number) => Row | undefined;
  names: Names;
  /** Load what these rows need. */
  ensure: (from: number, to: number) => void;
  reload: () => void;
  /** Show a row at another place, before the server has put it there. */
  shift: (from: number, to: number) => void;
  /** Ids of the rows from one place up to another, asked for in the order of the list. */
  idsOf: (from: number, to: number, signal?: AbortSignal) => Promise<string[]>;
}

/**
 * The rows of a list, loaded in blocks around what is on screen. A list of ten
 * thousand items opens as fast as one of ten.
 */
export function useRows(collection: string, query: ListQuery, fields: string[]): RowSource {
  const [, draw] = useReducer((n: number, _: void) => n + 1, 0);
  const key = `${collection}?${listParams(query)}&fields=${fields.join(',')}`;
  const store = useMemo(
    () => ({
      collection,
      blocks: new Map<number, Row[]>(),
      asked: new Set<number>(),
      /** What the rows of each block name. */
      named: new Map<number, { refs: Choice[]; media: MediaItem[] }>(),
      refs: new Map<string, Choice>(),
      media: new Map<string, MediaItem>(),
      total: undefined as number | undefined,
      counts: undefined as Counts | undefined,
      error: '',
      round: 0,
      abort: new AbortController(),
    }),
    [key],
  );
  const last = useRef<{ store: typeof store; counts?: Counts }>({ store });
  const shown = useRef<[number, number]>([0, 1]);

  async function load(block: number): Promise<void> {
    if (store.asked.has(block)) return;
    store.asked.add(block);
    const { round } = store;
    const { signal } = store.abort;
    try {
      const page = await listRows(
        collection,
        query,
        // The counts and the total of the whole list cost more than a block of it.
        { offset: block * BLOCK, limit: BLOCK, counts: store.counts === undefined, fields },
        signal,
      );
      if (signal.aborted || round !== store.round) return;
      store.blocks.set(block, page.rows);
      store.named.set(block, { refs: page.refs, media: page.media });
      const far = farBlocks(store.blocks.keys(), shown.current[0]);
      for (const gone of far) for (const kept of [store.blocks, store.named, store.asked]) kept.delete(gone);
      if (far.length) {
        store.refs.clear();
        store.media.clear();
      }
      for (const { refs, media } of far.length ? store.named.values() : [page]) {
        refs.forEach((ref) => store.refs.set(ref.id, ref));
        media.forEach((file) => store.media.set(file.id, file));
      }
      store.total = page.total;
      if (page.counts) store.counts = page.counts;
      store.error = '';
      last.current = { store, counts: store.counts ?? last.current.counts };
    } catch (cause) {
      if (signal.aborted || round !== store.round) return;
      store.asked.delete(block);
      store.error = messageOf(cause);
    }
    draw();
  }
  function ensure(from: number, to: number) {
    shown.current = [from, to];
    for (let block = Math.floor(from / BLOCK); block * BLOCK < Math.max(to, 1); block++) void load(block);
  }
  function reload() {
    // What is on screen stays until the answers are here.
    const [from, to] = shown.current;
    const first = Math.floor(from / BLOCK);
    for (const block of store.blocks.keys()) {
      if (block >= first && block * BLOCK < to) continue;
      store.blocks.delete(block);
      store.named.delete(block);
    }
    store.asked.clear();
    store.counts = undefined;
    store.round++;
    store.error = '';
    ensure(from, to);
    draw();
  }
  useEffect(() => {
    ensure(0, 1);
    return () => store.abort.abort();
  }, [store]);

  // The rows of the last search stay until the first of this one are here.
  const { current: old } = last;
  const stale = store.total === undefined && !store.error && old.store !== store && old.store.collection === collection;
  const seen = stale ? old.store : store;
  return {
    total: seen.total,
    counts: store.counts ?? (old.store.collection === collection ? old.counts : undefined),
    error: store.error,
    busy: seen.total === undefined && !store.error,
    stale,
    row: (index) => seen.blocks.get(Math.floor(index / BLOCK))?.[index % BLOCK],
    names: { refs: seen.refs, media: seen.media },
    ensure,
    reload,
    shift(from, to) {
      if (shiftIn(store.blocks, from, to)) draw();
    },
    async idsOf(from, to, signal) {
      const ids: string[] = [];
      while (from + ids.length < to) {
        const limit = Math.min(200, to - from - ids.length);
        const page = await listRows(collection, query, { offset: from + ids.length, limit, counts: false, fields: [] }, signal);
        ids.push(...page.rows.map((row) => row.id));
        if (!page.rows.length || from + ids.length >= page.total) break;
      }
      return ids;
    },
  };
}
