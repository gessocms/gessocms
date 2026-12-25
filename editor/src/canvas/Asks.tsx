import { messageOf } from '../api/message';
import type { VNode } from 'preact';
import { assist } from '../assist/offer';
import { uploadMedia, toPicked, type MediaItem } from '../media/api';
import { isMediaKind } from '../media/formats';
import { LinkPicker } from '../richtext/LinkPicker';

const named = (item: MediaItem) => ({ ...toPicked(item), name: item.name });

async function loadPicker(): Promise<typeof import('../media/MediaPicker')> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

/**
 * What the text on the canvas asks for. The canvas is a sandbox without access to the library, to
 * other pages or to the network, so the editor shows the pickers and sends the files.
 */
export async function answer(ask: { what?: unknown; file?: unknown; words?: unknown }, show: (view: VNode) => void, reply: (value: object) => void): Promise<void> {
  try {
    if (ask.what === 'upload' && ask.file instanceof File) reply({ value: named(await uploadMedia(ask.file, '')) });
    else if (ask.what === 'link') show(<LinkPicker words={typeof ask.words === 'string' ? ask.words : ''} onPick={(value) => reply({ value })} onClose={() => reply({})} />);
    else if ((ask.what === 'ai' || ask.what === 'ai-part') && typeof ask.words === 'string') {
      reply({ value: await assist({ what: 'text', text: ask.words, part: ask.what === 'ai-part', about: globalThis.__gesso?.store.getState().page?.name }) });
    } else if (isMediaKind(ask.what)) {
      const kind = ask.what;
      const { MediaPicker } = await loadPicker();
      show(<MediaPicker kind={kind} onChoose={(item) => reply({ value: named(item) })} onClose={() => reply({})} />);
    } else reply({});
  } catch (cause) {
    reply({ error: messageOf(cause) });
  }
}
