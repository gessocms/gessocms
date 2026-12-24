import type { VNode } from 'preact';
import { uploadMedia, toPicked, type MediaItem } from '../media/api';
import { isMediaKind } from '../media/formats';
import { LinkPicker } from '../richtext/LinkPicker';
import { t } from '../words';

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
    else if (isMediaKind(ask.what)) {
      const kind = ask.what;
      const { MediaPicker } = await loadPicker();
      show(<MediaPicker kind={kind} onChoose={(item) => reply({ value: named(item) })} onClose={() => reply({})} />);
    } else reply({});
  } catch (cause) {
    reply({ error: cause instanceof Error ? cause.message : t('canvas.Asks.the_upload_did_not_finish') });
  }
}
