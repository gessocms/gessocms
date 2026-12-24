import { useState } from 'preact/hooks';
import { messageOf } from '../api/request';
import { HERE } from '../collections/zones';
import { saveSite } from '../pages/liveApi';
import { Button } from '../ui/controls';
import { zoneWords as words } from '../words/zones';
import { knowZone, plannedText, zonePlace } from './siteZone';

/**
 * Asked until somebody answers: a site from before it had a time zone keeps
 * UTC, and only an owner may change what visitors read.
 */
export function ZoneOffer({ siteId, answered }: { siteId: string; answered: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  async function choose(timeZone: string) {
    if (busy) return;
    wait(true);
    fail('');
    try {
      const site = await saveSite(siteId, { timeZone });
      if (!site) return;
      knowZone(site.timeZone);
      answered();
    } catch (cause) {
      fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <section class="overview-card zone-offer" aria-label={words.title}>
      <p>{words.offer(plannedText(Date.now(), false, HERE))}</p>
      <div>
        <Button variant="primary" disabled={busy} onClick={() => void choose(HERE)}>{busy ? words.busy : words.use(zonePlace(HERE))}</Button>
        <Button disabled={busy} onClick={() => void choose('UTC')}>{words.utc}</Button>
      </div>
      {error && <p role="alert">{words.failed} {error}</p>}
    </section>
  );
}
