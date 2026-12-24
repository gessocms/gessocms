import type { ComponentChildren } from 'preact';
import { Input } from '../ui/controls';
import { publish as words } from '../words/publish';
import { plannedText, siteZone, zonePlace } from './siteZone';
import type { Plan } from '../pages/plans';

export interface Time {
  day: boolean;
  /** What the clocks of the site show. */
  local: string;
}

/** Now, or a day somebody chooses. */
export function When({ time, set, plan, due, disabled, errors, children }: {
  time: Time;
  set: (next: Time) => void;
  plan: Plan | null;
  /** The publication date decides. */
  due?: string;
  disabled: boolean;
  errors: { at: (field: string) => object; note: (field: string) => ComponentChildren };
  children?: ComponentChildren;
}) {
  const { when } = words;
  const planned = plan?.status === 'pending' ? plan : undefined;
  const together = planned?.with ?? [];
  return (
    <fieldset class="panel-when" disabled={disabled}>
      <legend>{when.title}</legend>
      {planned && (
        <p role="status">
          {when.planned(plannedText(planned.publish_at, true))}
          {together.length > 0 && <> {when.together} {together.slice(0, 5).map((other) => `“${other.title || 'Untitled'}”`).join(', ')}
            {together.length > 5 && ` + ${together.length - 5}`}.</>}
        </p>
      )}
      {plan && ['stale', 'failed'].includes(plan.status) && (
        <p class="attention" role="status">{when.stopped} {plannedText(plan.publish_at, true)}.{plan.reason && ` ${plan.reason}`}</p>
      )}
      {children}
      {due ? <p>{when.due(plannedText(due, true))} {when.until} {when.running}</p> : <>
      <label><input type="radio" name="when" checked={!time.day} onChange={() => set({ ...time, day: false })} /> {when.now}</label>
      <label><input type="radio" name="when" checked={time.day} onChange={() => set({ ...time, day: true })} /> {when.day}</label>
      {time.day && (
        <div class="panel-day">
          <label>
            {when.zone(zonePlace(siteZone()))}
            <Input type="datetime-local" value={time.local} onInput={(e) => set({ day: true, local: e.currentTarget.value })} {...errors.at('publish_at')} />
          </label>
          {errors.note('publish_at')}
          <small>{when.until} {when.running}</small>
        </div>
      )}
      </>}
    </fieldset>
  );
}
