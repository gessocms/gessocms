import { messageOf } from '../api/message';
import type { VNode } from 'preact';
import { useId, useState } from 'preact/hooks';
import { assist } from '../assist/offer';
import { uploadMedia, toPicked, type MediaItem } from '../media/api';
import { isMediaKind } from '../media/formats';
import { completeLink } from '../richtext/allow';
import { LinkPicker } from '../richtext/LinkPicker';
import { Button, Dialog, Input } from '../ui/controls';
import { t } from '../words';

const named = (item: MediaItem) => ({ ...toPicked(item), name: item.name });

async function loadPicker(): Promise<typeof import('../media/MediaPicker')> {
  const url = './media.js';
  return import.meta.env.DEV ? import('../media/MediaPicker') : import(/* @vite-ignore */ url);
}

/** Where the words that are selected on the page lead: something of this site, or an address. An empty `href` takes the link away. */
export function LinkFor({ href: now, reply }: { href: string; reply: (value: object) => void }) {
  const [typing, type] = useState(!!now);
  const [href, set] = useState(now);
  const [problem, fail] = useState('');
  const id = useId();
  const done = (href: string) => reply({ value: { href } });
  const address = completeLink(href);
  // Words are not an address: they look for a page.
  const words = !address && !/^[a-z][\w+.-]*:/i.test(href.trim()) ? href.trim() : '';
  if (!typing) return <LinkPicker words={words} onPick={({ href }) => done(href)} onClose={() => reply({})} onType={() => type(true)} />;
  return (
    <Dialog title={now ? t('richtext.Panels.edit_link') : t('richtext.Panels.add_a_link')} class="link-for" onDismiss={() => reply({})}>
      <form onSubmit={(e) => {
        e.preventDefault();
        if (address) done(address);
        else if (words) type(false);
        else fail(href.trim() ? t('richtext.Panels.use_a_web_address_an') : t('richtext.Panels.enter_an_address'));
      }}>
        <label for={id}>{t('richtext.Panels.link_to')}</label>
        <Input id={id} value={href} placeholder={t('richtext.Panels.type_an_address_or_search')} inputMode="url" autocomplete="off" spellcheck={false}
          aria-invalid={!!problem} aria-describedby={problem ? `${id}-problem` : undefined}
          onInput={(e) => {
            set(e.currentTarget.value);
            fail('');
          }} />
        {problem && <p id={`${id}-problem`} role="alert">{problem}</p>}
        <div class="confirm-actions">
          <Button variant="ghost" onClick={() => { set(''); type(false); }}>{t('richtext.Panels.choose_from_this_site')}</Button>
          {now && <Button variant="danger" onClick={() => done('')}>{t('richtext.Panels.remove_link')}</Button>}
          <Button type="submit" variant="primary">{words ? t('richtext.Panels.search_this_site') : now ? t('richtext.Panels.save') : t('richtext.Panels.add_link')}</Button>
        </div>
      </form>
    </Dialog>
  );
}

/**
 * What the text on the canvas asks for. The canvas is a sandbox without access to the library, to
 * other pages or to the network, so the editor shows the pickers and sends the files.
 */
export async function answer(ask: { what?: unknown; file?: unknown; words?: unknown; href?: unknown }, show: (view: VNode) => void, reply: (value: object) => void): Promise<void> {
  try {
    if (ask.what === 'upload' && ask.file instanceof File) reply({ value: named(await uploadMedia(ask.file, '')) });
    else if (ask.what === 'link' && typeof ask.href === 'string') show(<LinkFor href={ask.href} reply={reply} />);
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
