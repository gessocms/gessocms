import { render } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import type { Node } from '../state/types';
import { t } from '../words';
import './bar.css';

const INSTALL = 'https://docs.gessocms.com/run/install/';
const INSTALL_FREE = 'https://github.com/gessocms/gessocms';
const CLOUD = 'https://gessocms.com';

const clock = (at: number) => new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(at);

const TRIES = 40;

function firstPrice(node: Node): Node | undefined {
  const text = 'text' in node.props ? node.props.text : '';
  if (typeof text === 'string' && /^\p{Sc}\s?\d/u.test(text)) return node;
  for (const child of node.children) {
    const found = firstPrice(child);
    if (found) return found;
  }
}

/** On a phone the first price is below the picture, where the bar lies. Bring it above the bar, once it is there. */
function showPrice(id: string, bar: HTMLElement): () => void {
  const view = () => document.querySelector<HTMLIFrameElement>('.canvas-frame');
  const ask = (what: object) => view()?.contentWindow?.postMessage(what, '*');
  let tries = 0;
  const timer = setInterval(() => (++tries > TRIES ? stop() : ask({ type: 'gesso:where', id })), 250);
  const hear = ({ source, data }: MessageEvent) => {
    const frame = view();
    if (!frame || source !== frame.contentWindow || data?.what !== 'at' || data.id !== id) return;
    stop();
    const below = frame.getBoundingClientRect().top + data.y + data.height + 24 - bar.getBoundingClientRect().top;
    if (below > 0) ask({ type: 'gesso:scroll', by: below });
  };
  const stop = () => {
    clearInterval(timer);
    removeEventListener('message', hear);
  };
  addEventListener('message', hear);
  return stop;
}

/**
 * What a visitor of the public demo has to know: what to try first, that this is a copy of their own, and until when.
 * `page` is the page with the prices. The hint goes with the first change.
 */
export function Bar({ until, page, host, playground }: { until: number; page: string; host: GessoHost; playground?: boolean }) {
  const { store } = host;
  const [changed, change] = useState(false);
  const [over, end] = useState(false);
  const [left, setLeft] = useState(() => Math.max(0, until - Date.now()));
  const open = host.useDoc((state) => state.page?.id);
  const bar = useRef<HTMLElement>(null);
  const [touch] = useState(() => !!globalThis.matchMedia?.('(pointer: coarse)').matches);
  useEffect(() => store.subscribe(() => store.canUndo() && change(true)), [store]);
  useEffect(() => {
    const timer = setTimeout(() => end(true), until - Date.now());
    return () => clearTimeout(timer);
  }, [until]);
  useEffect(() => {
    if (!playground) return;
    const tick = () => setLeft(Math.max(0, until - Date.now()));
    const id = setInterval(tick, 15_000);
    return () => clearInterval(id);
  }, [until, playground]);
  useEffect(() => {
    const root = open === page && globalThis.matchMedia?.('(max-width: 760px)').matches && store.getState().page?.root;
    const price = root && firstPrice(root);
    return price ? showPrice(price.id, bar.current!) : undefined;
  }, [open]);
  const minutes = Math.max(1, Math.ceil(left / 60_000));
  return <section class="demo-bar" ref={bar} aria-label={playground ? t('demo.Bar.playground') : t('demo.Bar.demo')}>
    {playground ? (
      over || left === 0
        ? <p role="status"><strong>{t('demo.Bar.this_playground_has_ended')}</strong></p>
        : <p>{t('demo.Bar.this_is_a_playground_it_resets', { n: minutes })}</p>
    ) : over ? <p role="status"><strong>{t('demo.Bar.your_copy_is_gone')}</strong></p> : <p>
      {!changed && open === page && <strong>{touch ? t('demo.Bar.tap_a_price_and_change') : t('demo.Bar.click_a_price_and_change')} </strong>}
      <span>{t('demo.Bar.only_you_see_this_copy', { time: clock(until) })} </span>
      <a href="/demo?about">{t('demo.Bar.about_the_demo')}</a>
    </p>}
    {!playground && over && <a class="button" href="/demo?again">{t('demo.Bar.open_a_new_one')}</a>}
    {playground ? <>
      <a class="button" href={INSTALL_FREE} target="_blank" rel="noreferrer">{t('demo.Bar.install_free')}</a>
      <a class="button" href={CLOUD} target="_blank" rel="noreferrer">{t('demo.Bar.get_gessocms_cloud')}</a>
    </> : <a class="button" href={INSTALL} target="_blank" rel="noreferrer">{t('demo.Bar.install_gesso')}</a>}
  </section>;
}

// The server puts this script and what it needs to know into the page of a visitor (demo/front.rs).
const told = document.querySelector<HTMLMetaElement>('meta[name=gesso-demo]');
const host = globalThis.__gesso;
if (told && host) {
  const place = document.body.appendChild(document.createElement('div'));
  render(<Bar until={Date.now() + Number(told.content)} page={told.dataset.page ?? ''} host={host} playground={told.dataset.kind === 'playground'} />, place);
}
