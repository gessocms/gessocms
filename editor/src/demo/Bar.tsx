import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { GessoHost } from '../state';
import { t } from '../words';
import './bar.css';

const INSTALL = 'https://docs.gessocms.com/run/install/';

const clock = (at: number) => new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(at);

/**
 * What a visitor of the public demo has to know: what to try first, that this is a copy of their own, and until when.
 * `page` is the page with the prices. The hint goes with the first change.
 */
export function Bar({ until, page, host }: { until: number; page: string; host: GessoHost }) {
  const { store } = host;
  const [changed, change] = useState(false);
  const [over, end] = useState(false);
  const open = host.useDoc((state) => state.page?.id);
  useEffect(() => store.subscribe(() => store.canUndo() && change(true)), [store]);
  useEffect(() => {
    const timer = setTimeout(() => end(true), until - Date.now());
    return () => clearTimeout(timer);
  }, [until]);
  return <section class="demo-bar" aria-label={t('demo.Bar.demo')}>
    {over ? <p role="status"><strong>{t('demo.Bar.your_copy_is_gone')}</strong></p> : <p>
      {!changed && open === page && <strong>{t('demo.Bar.click_a_price_and_change')} </strong>}
      <span>{t('demo.Bar.only_you_see_this_copy', { time: clock(until) })} </span>
      <a href="/demo?about">{t('demo.Bar.about_the_demo')}</a>
    </p>}
    {over && <a class="button" href="/demo?again">{t('demo.Bar.open_a_new_one')}</a>}
    <a class="button" href={INSTALL} target="_blank" rel="noreferrer">{t('demo.Bar.install_gesso')}</a>
  </section>;
}

// The server puts this script and what it needs to know into the page of a visitor (demo/front.rs).
const told = document.querySelector<HTMLMetaElement>('meta[name=gesso-demo]');
const host = globalThis.__gesso;
if (told && host) {
  const place = document.body.appendChild(document.createElement('div'));
  render(<Bar until={Date.now() + Number(told.content)} page={told.dataset.page ?? ''} host={host} />, place);
}
