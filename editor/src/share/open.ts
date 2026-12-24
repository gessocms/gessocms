import type { Draft } from './api';

/** On the button in the menus. Apart from the other words, which load with the dialog. */
export const SHARE = 'Share a preview';

/** Load the dialog when it is first asked for. Rejects when it cannot be loaded. */
export async function sharePreview(draft: Draft): Promise<void> {
  const url = './share.js';
  const { openShare }: typeof import('./ShareDialog') =
    import.meta.env.DEV ? await import('./ShareDialog') : await import(/* @vite-ignore */ url);
  openShare(draft);
}
