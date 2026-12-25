import { useEffect, useState } from 'preact/hooks';
import { can } from '../state/role';
import { Button } from '../ui/controls';
import { PublishPanel, type PanelProps } from './Panel';
import { t } from '../words';

export { PublishPanel };

/** The panel for a page or a design, which compares two trees. */
export function PagePanel({ backToLive, ...props }: Omit<PanelProps, 'changes'> & { backToLive: () => Promise<void> }) {
  return (
    <PublishPanel {...props} changes={({ revision, busy, unread }) => (
      <Compare id={props.subject.id} revision={revision} closed={unread}>
        {can('edit') && <Button disabled={busy} onClick={() => void backToLive()}>{t('versions.history.back')}</Button>}
      </Compare>
    )} />
  );
}

type Changes = typeof import('../pages/Changes').Changes;
function Compare(props: Parameters<Changes>[0]) {
  const [View, set] = useState<Changes>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    const url = './changes.js';
    void (import.meta.env.DEV ? import('../pages/Changes') : import(/* @vite-ignore */ url)).then((m) => set(() => m.Changes), () => fail(true));
  }, []);
  return View ? <View {...props} /> : <p role="status">{failed ? t('versions.history.versionFailed') : t('versions.history.loading')}</p>;
}
