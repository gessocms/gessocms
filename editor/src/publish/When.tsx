import type { ComponentChildren } from 'preact';
import { useEffect, useRef } from 'preact/hooks';
import { Input } from '../ui/controls';
import { plannedText, siteZone, zonePlace } from './siteZone';
import type { ApprovalState } from '../pages/Approval';
import type { Plan } from '../pages/plans';
import { follows } from './plan';
import { t } from '../words';

export interface Time {
  day: boolean;
  /** What the clocks of the site show. */
  local: string;
}

/** Now, or a day somebody chooses. */
export function When({ time, set, plan, approval, due, start, disabled, errors, children }: {
  time: Time;
  set: (next: Time) => void;
  plan: Plan | null;
  approval: ApprovalState;
  /** The publication date decides. */
  due?: string;
  /** They came to choose a day. */
  start?: boolean;
  disabled: boolean;
  errors: { at: (field: string) => object; note: (field: string) => ComponentChildren };
  children?: ComponentChildren;
}) {
  const planned = plan?.status === 'pending' ? plan : undefined;
  const together = planned?.with ?? [];
  const day = useRef<HTMLDivElement>(null);
  const before = useRef(time.day && !start);
  const first = useRef(start);
  // The day comes into sight. Only whoever came for it is taken there, and not whoever still chooses with the arrow keys.
  useEffect(() => {
    if (first.current) day.current?.querySelector('input')?.focus({ preventScroll: true });
    if (time.day && !before.current) day.current?.scrollIntoView?.({ block: 'center' });
    first.current = false;
    before.current = time.day;
  }, [time.day]);
  return (
    <fieldset class="panel-when" disabled={disabled}>
      <legend class="sr-only">{t('publish.when.title')}</legend>
      {planned && (
        <p class={planned.current === false ? 'attention' : undefined} role="status">
          {t('publish.when.planned', { when: plannedText(planned.publish_at, true) })}
          {' '}{follows(planned, approval)}
          {together.length > 0 && <> {t('publish.when.together')} {together.slice(0, 5).map((other) => `“${other.title || t('publish.When.untitled')}”`).join(', ')}
            {together.length > 5 && ` + ${together.length - 5}`}.</>}
        </p>
      )}
      {plan && ['stale', 'failed'].includes(plan.status) && (
        <p class="attention" role="status">{t('publish.when.stopped')} {plannedText(plan.publish_at, true)}.{plan.reason && ` ${plan.reason}`}</p>
      )}
      {children}
      {due ? <p>{t('publish.when.due', { when: plannedText(due, true) })} {t('publish.when.until')} {t('publish.when.running')}</p> : <>
      <div class="panel-choice">
      <label><input type="radio" name="when" checked={!time.day} onChange={() => set({ ...time, day: false })} /> {t('publish.when.now')}</label>
      <label><input type="radio" name="when" checked={time.day} onChange={() => set({ ...time, day: true })} /> {t('publish.when.day')}</label>
      </div>
      {planned && !time.day && <small>{t('publish.when.ends')}</small>}
      {time.day && (
        <div class="panel-day" ref={day}>
          <label>
            {t('publish.when.zone', { place: zonePlace(siteZone()) })}
            <Input type="datetime-local" value={time.local} onInput={(e) => set({ day: true, local: e.currentTarget.value })} {...errors.at('publish_at')} />
          </label>
          {errors.note('publish_at')}
          <small>{!planned && t('publish.when.until')} {t('publish.when.running')}</small>
        </div>
      )}
      </>}
    </fieldset>
  );
}
