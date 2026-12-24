import { useState } from 'preact/hooks';
import { messageOf } from '../api/message';
import { HERE } from '../collections/zones';
import { saveSite } from '../pages/liveApi';
import { Button } from '../ui/controls';
import { Problem } from '../ui/loaded';
import { DaysQuestion, unclearIn, type MidnightDates, type Unclear } from './DaysQuestion';
import { knowZone, plannedText, zonePlace } from './siteZone';
import { t } from '../words';

/**
 * Asked until somebody answers: a site from before it had a time zone keeps
 * UTC, and only an owner may change what visitors read.
 */
export function ZoneOffer({ siteId, answered }: { siteId: string; answered: () => void }) {
  const [busy, wait] = useState(false);
  const [error, fail] = useState('');
  const [unclear, ask] = useState<Unclear>();
  async function choose(timeZone: string, midnightDates?: MidnightDates) {
    if (busy) return;
    wait(true);
    fail('');
    try {
      const site = await saveSite(siteId, { timeZone, ...(midnightDates && { midnightDates }) });
      if (!site) return;
      knowZone(site.timeZone);
      answered();
    } catch (cause) {
      const question = unclearIn(cause, timeZone);
      if (question) ask(question);
      else fail(messageOf(cause));
    } finally {
      wait(false);
    }
  }
  return (
    <section class="home-ask" aria-label={t('publish.zones.title')}>
      {unclear ? <DaysQuestion about={unclear} busy={busy} answer={is => void choose(unclear.zone, is)} /> : <>
        <p>{t('publish.zones.offer', { here: plannedText(Date.now(), false, HERE) })}</p>
        <div>
          <Button disabled={busy} onClick={() => void choose(HERE)}>{busy ? t('publish.zones.busy') : t('publish.zones.use', { here: zonePlace(HERE) })}</Button>
          <Button disabled={busy} onClick={() => void choose('UTC')}>{t('publish.zones.utc')}</Button>
        </div>
      </>}
      {error && <Problem>{t('publish.zones.failed')} {error}</Problem>}
    </section>
  );
}
