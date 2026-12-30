import { render } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { t } from '../words';
import './bar.css';

const INSTALL_FREE = 'https://github.com/gessocms/gessocms';
const CLOUD = 'https://gessocms.com';

export function PlaygroundBar({ until }: { until: number }) {
  const [left, setLeft] = useState(() => Math.max(0, until - Date.now()));
  useEffect(() => {
    const tick = () => setLeft(Math.max(0, until - Date.now()));
    const id = setInterval(tick, 15_000);
    const end = setTimeout(tick, Math.max(0, until - Date.now()));
    return () => {
      clearInterval(id);
      clearTimeout(end);
    };
  }, [until]);
  const over = left === 0;
  const minutes = Math.max(1, Math.ceil(left / 60_000));
  return <section class="demo-bar" aria-label={t('demo.Bar.playground')}>
    {over
      ? <p role="status"><strong>{t('demo.Bar.this_playground_has_ended')}</strong></p>
      : <p>{t('demo.Bar.this_is_a_playground_it_resets', { n: minutes })}</p>}
    <a class="button" href={INSTALL_FREE} target="_blank" rel="noreferrer">{t('demo.Bar.install_free')}</a>
    <a class="button" href={CLOUD} target="_blank" rel="noreferrer">{t('demo.Bar.get_gessocms_cloud')}</a>
  </section>;
}

const told = document.querySelector<HTMLMetaElement>('meta[name=gesso-demo]');
if (told && globalThis.__gesso) {
  const place = document.body.appendChild(document.createElement('div'));
  render(<PlaygroundBar until={Date.now() + Number(told.content)} />, place);
}
