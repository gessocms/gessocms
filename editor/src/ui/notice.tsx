import { useEffect, useState } from 'preact/hooks';
import { Button, Close } from './controls';
import { useArrived } from './arrived';
import './notice.css';
import { t } from '../words';

export interface Notice {
  text: string;
  /** Something to do about it, such as taking it back. */
  action?: { label: string; run: () => void };
  /** Somewhere to look at the result. */
  link?: { label: string; href: string };
}

const SHOWN_MS = 8000;
let current: Notice | undefined;
const watchers = new Set<() => void>();
const changed = () => watchers.forEach((watcher) => watcher());

/** Say what just happened, on this screen or the next one. */
export function announce(notice: Notice | string): void {
  current = typeof notice === 'string' ? { text: notice } : notice;
  changed();
}

/** Take it away, unless something else is said by now. */
export function withdraw(notice: Notice): void {
  if (current !== notice) return;
  current = undefined;
  changed();
}

export function Notices() {
  const [notice, setNotice] = useState(current);
  const [kept, keep] = useState(false);
  useEffect(() => {
    const update = () => setNotice(current);
    watchers.add(update);
    update();
    return () => void watchers.delete(update);
  }, []);
  useEffect(() => {
    if (!notice || kept) return;
    const timer = setTimeout(() => {
      current = undefined;
      changed();
    }, SHOWN_MS);
    return () => clearTimeout(timer);
  }, [notice, kept]);
  const close = () => {
    current = undefined;
    keep(false);
    changed();
  };
  useArrived(notice?.text, close);
  return (
    <div class="notices" role="status">
      {notice && (
        <div
          class="notice"
          onPointerEnter={() => keep(true)}
          onPointerLeave={() => keep(false)}
          onFocusIn={() => keep(true)}
          onFocusOut={() => keep(false)}
        >
          <span>{notice.text}</span>
          {notice.link && (
            <a href={notice.link.href} target="_blank" rel="noopener">
              {notice.link.label}
            </a>
          )}
          {notice.action && (
            <Button
              variant="ghost"
              onClick={() => {
                const { run } = notice.action!;
                close();
                run();
              }}
            >
              {notice.action.label}
            </Button>
          )}
          <Close label={t('ui.notice.dismiss')} onClick={close} />
        </div>
      )}
    </div>
  );
}
