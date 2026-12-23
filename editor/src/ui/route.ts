import { useEffect, useState } from 'preact/hooks';
import { onBack } from './back';
import { mayLeave } from './unsaved';

const followers = new Set<() => void>();

/** Show another screen of the dashboard. False when somebody wants to stay with what they typed. */
export function go(url: string): boolean {
  if (!mayLeave()) return false;
  history.pushState(null, '', url);
  followers.forEach((follow) => follow());
  return true;
}

/** Change the address of what is on screen, such as a filter, without a step for the Back button. */
export function stay(url: string): void {
  history.replaceState(history.state, '', url);
  followers.forEach((follow) => follow());
}

/** Hear of every change of the address: links inside the dashboard, Back and Forward. */
export function onRoute(follow: () => void): () => void {
  followers.add(follow);
  const stop = onBack(follow);
  return () => {
    followers.delete(follow);
    stop();
  };
}

/** The part of the address behind `?`. */
export function useSearch(): string {
  const [search, setSearch] = useState(() => location.search);
  useEffect(() => onRoute(() => setSearch(location.search)), []);
  return search;
}

/** For links: follow them here, unless the browser is asked for a new tab or window. */
export function follow(event: MouseEvent): void {
  if (event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  const link = (event.currentTarget as HTMLElement).closest('a') ?? (event.target as HTMLElement).closest('a');
  if (!link?.search || link.target) return;
  event.preventDefault();
  if (go(link.search)) scrollTo(0, 0);
}
