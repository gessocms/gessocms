import type { ComponentChildren } from 'preact';
import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { t } from '../words';

type Views = typeof import('./Later');

/** A closed line whose file comes when somebody opens it. */
export function More({ title, open: first = false, class: extra, children }: {
  title: string;
  open?: boolean;
  class: string;
  children: (views: Views) => ComponentChildren;
}) {
  const [views, set] = useState<Views>();
  const [failed, fail] = useState('');
  const load = () => {
    if (views) return;
    const url = './later.js';
    void (import.meta.env.DEV ? import('./Later') : (import(/* @vite-ignore */ url) as Promise<Views>)).then((all) => set(all), (cause) => fail(messageOf(cause)));
  };
  return (
    <details class={extra} open={first} onToggle={(event) => event.currentTarget.open && load()}>
      <summary>{title}</summary>
      {views ? children(views) : <p role="status">{failed || t('publish.More.loading')}</p>}
    </details>
  );
}
