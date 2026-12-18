import { useEffect, useState } from 'preact/hooks';

// Existing links to an inspector tab should open the complete workspace.
export const building = () => ['#design', '#ai', '#content'].includes(location.hash);
export function useBuildMode() {
  const [build, setBuild] = useState(building);
  useEffect(() => {
    const sync = () => setBuild(building());
    sync();
    addEventListener('hashchange', sync);
    return () => removeEventListener('hashchange', sync);
  }, []);
  return build;
}

export function switchMode(build: boolean) {
  history.replaceState(null, '', build ? '#design' : '#edit');
  dispatchEvent(new Event('hashchange'));
}
