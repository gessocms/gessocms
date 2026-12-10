import { useEffect, useRef, useState } from 'preact/hooks';
import { store, type DocState, type DocStore } from './store';

export function useDoc(): DocState;
export function useDoc<T>(select: (state: DocState) => T, s?: DocStore): T;
export function useDoc<T = DocState>(select?: (state: DocState) => T, s: DocStore = store): T {
  const sel = select ?? ((st: DocState) => st as T);
  const selRef = useRef(sel);
  selRef.current = sel;
  const [value, setValue] = useState(() => sel(s.getState()));
  useEffect(() => {
    const emit = () => {
      const next = selRef.current(s.getState());
      setValue((prev) => (Object.is(prev, next) ? prev : next));
    };
    emit();
    return s.subscribe(emit);
  }, [s]);
  return value;
}
