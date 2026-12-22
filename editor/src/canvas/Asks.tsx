import type { VNode } from 'preact';
import { uploadMedia, toPicked } from '../media/api';
import { LinkPicker } from '../richtext/LinkPicker';

async function loadPicker(): Promise<typeof import('../media/MediaPicker')> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

/**
 * What the text on the canvas asks for. The canvas is a sandbox without access to the library, to
 * other pages or to the network, so the editor shows the pickers and sends the files.
 */
export async function answer(ask: { what?: unknown; file?: unknown }, show: (view: VNode) => void, reply: (value: object) => void): Promise<void> {
  try {
    if (ask.what === 'upload' && ask.file instanceof File) reply({ value: toPicked(await uploadMedia(ask.file, '')) });
    else if (ask.what === 'link') show(<LinkPicker onPick={(value) => reply({ value })} onClose={() => reply({})} />);
    else if (ask.what === 'media') {
      const { MediaPicker } = await loadPicker();
      show(<MediaPicker onPick={(value) => reply({ value })} onClose={() => reply({})} />);
    } else reply({});
  } catch (cause) {
    reply({ error: cause instanceof Error ? cause.message : 'The upload did not finish.' });
  }
}
