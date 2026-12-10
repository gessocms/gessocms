import { useEffect } from 'preact/hooks';
import { createClient } from './api';
import { Shell } from './shell';
import { store } from './state';

export function App() {
  useEffect(() => {
    const api = createClient();
    api
      .listPages()
      .then((pages) => (pages[0] ? api.getPage(pages[0].id) : null))
      .then((page) => page && store.load(page))
      .catch((err) => console.error('failed to load page', err));
  }, []);
  return <Shell />;
}
