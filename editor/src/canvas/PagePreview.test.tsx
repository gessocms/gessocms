// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, expect, it, vi } from 'vitest';
import type { Node } from '../state/types';
import { PagePreview } from './PagePreview';

vi.mock('./document', () => ({ openFrame: () => {} }));
afterEach(() => vi.unstubAllGlobals());

const text = (id: string, words: string): Node => ({ id, kind: 'text', props: { text: words }, children: [] });
const page = (...children: Node[]): Node => ({ id: 'root', kind: 'page', props: {}, children: [{ id: 'one', kind: 'part', props: { part: 'call' }, children }] });

/** The words that the canvas is told to draw. */
async function drawn(root: Node, marks?: string[]): Promise<unknown> {
  vi.stubGlobal('fetch', async (url: string) =>
    Response.json(url.endsWith('/canvas') ? { siteId: 's' } : { parts: [{ id: 'call', name: 'Call us', blocks: [text('t', 'Call us')] }] }));
  const host = document.body.appendChild(document.createElement('div'));
  await act(() => render(<PagePreview pageId="p" root={root} title="Preview" marks={marks} />, host));
  const frame = host.querySelector('iframe')!.contentWindow!;
  const said = vi.spyOn(frame, 'postMessage').mockImplementation(() => {});
  dispatchEvent(new MessageEvent('message', { source: frame, data: { type: 'gesso:ready' } }));
  await vi.waitFor(() => expect(said).toHaveBeenCalledTimes(2));
  render(null, host);
  return (said.mock.calls[1]![0] as { tree: Node }).tree.children[0]!.children.map((node) => (node.props as { text: string }).text);
}

it('puts the blocks of a shared part in place', async () => {
  expect(await drawn(page())).toEqual(['Call us']);
});

it('keeps what the history marked inside a shared part', async () => {
  expect(await drawn(page(text('one.t', 'marked')), [])).toEqual(['marked']);
});
