import { useScreen } from '../ui/loaded';

/** What is still open on a site that visitors see. It loads after the rest: nobody waits for it. */
export function StillOpen(props: { siteId: string; list?: string }) {
  const { screen } = useScreen<typeof import('./Reminders')>(() => {
    const url = './reminders.js';
    return import.meta.env.DEV ? import('./Reminders') : import(/* @vite-ignore */ url);
  });
  return screen ? <screen.Reminders {...props} /> : null;
}
