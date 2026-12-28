/**
 * Tells the others where this person writes. Only while somebody else has the same page or item open,
 * and only when it is another place than before: nothing is sent for somebody who writes alone.
 */
import { t } from '../words';

const PAUSE_MS = 400;

export class Whereabouts {
  private place = '';
  private told = '';
  private others = false;
  private timer?: ReturnType<typeof setTimeout>;

  /** `address` answers with the address of the list of people, or nothing where there is none. */
  constructor(private address: () => string | undefined) {}

  /** A block, or a field with the number of the paragraph. Nothing for a cursor that is elsewhere. */
  at(place: string): void {
    this.place = place;
    this.plan();
  }

  /** Whether somebody else is there. Whoever comes later has not heard anything yet. */
  met(others: boolean): void {
    if (others && !this.others) this.told = '';
    this.others = others;
    this.plan();
  }

  private plan(): void {
    if (!this.others || this.place === this.told || this.timer) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      const url = this.address();
      if (!url || !this.others || this.place === this.told) return;
      this.told = this.place;
      // A sign of life like the others. When it gets lost, the next place says it again.
      void fetch(`${url}&place=${encodeURIComponent(this.place)}`).catch(() => {});
    }, PAUSE_MS);
  }
}

/** Who writes at this place, or in one of its paragraphs. */
export const whoIsAt = <P extends { name: string; you: boolean; place?: string }>(people: readonly P[], place: string): P[] =>
  people.filter((person) => !person.you && !!place && (person.place === place || !!person.place?.startsWith(place + '/')));

/** For the place that is about to be written in. */
export const writingHere = (names: readonly string[]): string =>
  names.length > 1 ? t('api.whereabouts.are_writing_here', { names: names.join(', ') }) : t('api.whereabouts.is_writing_here', { name: names[0] ?? '' });
