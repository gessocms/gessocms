import { useEffect, useState } from 'preact/hooks';
import { store, type DocState, type DocStore } from './store';

export function useDoc(s: DocStore = store): DocState {
  const [state, setState] = useState(s.getState());
  useEffect(() => {
    setState(s.getState());
    return s.subscribe(() => setState(s.getState()));
  }, [s]);
  return state;
}
