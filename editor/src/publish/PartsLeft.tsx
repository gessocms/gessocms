import { t } from '../words';

/** Names shared parts with something that visitors do not see yet, and leads to them. */
export function PartsLeft({ parts }: { parts: { id: string; title: string }[] }) {
  return <>
    {t('publish.said.parts', { count: parts.length })}{' '}
    {parts.map(({ id, title }, i) => <span key={id}>{i > 0 && ', '}<a href={`?page=${encodeURIComponent(id)}#design`}>{title || t('collections.AlsoDrafts.untitled')}</a></span>)}
  </>;
}
