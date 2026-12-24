import { useEffect, useState } from 'preact/hooks';
import { can } from '../state/role';

// Existing links to an inspector tab should open the complete workspace.
// Without the permission, only what suggests changes opens beside the page.
export const building = () => (can('design') ? ['#design', '#ai', '#content'] : ['#ai']).includes(location.hash);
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

export function switchMode(mode: 'edit' | 'build' | 'ai') {
  history.replaceState(null, '', mode === 'build' ? '#design' : '#' + mode);
  dispatchEvent(new Event('hashchange'));
}
