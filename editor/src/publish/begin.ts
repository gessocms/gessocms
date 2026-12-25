import { approvedGoes, checksOf, goesAtOnce, isMoved, isUnseen, olderText, sorted, type Checks } from './checks';
import { plannedFor, type Subject } from './subject';
import { partsLeft, tell } from './went';

/**
 * Publish what needs no question at once. Otherwise say what there is to
 * decide about. `null`: it is online or planned. `undefined`: nobody knows, and the panel
 * asks again. `approved`: this person approved the draft a moment ago.
 */
export async function begin(subject: Subject, look: (checks: Checks) => void, approved = false): Promise<Checks | null | undefined> {
  await subject.flush();
  const checks = await checksOf(subject.kind, subject.id).catch(() => undefined);
  if (!checks || !(goesAtOnce(checks) || (approved && approvedGoes(checks)))) return checks;
  const done = await subject.publish({ seen: checks.seen }).catch((cause: unknown) => {
    // Somebody was faster. The panel shows what is new.
    if (isMoved(cause)) return undefined;
    throw cause;
  });
  if (!done) return undefined;
  const at = plannedFor(done);
  if (at) {
    tell({ what: 'planned', subject, at });
    return null;
  }
  const { older } = sorted(checks);
  tell({ what: 'online', subject, done, older: olderText(older), unseen: isUnseen(checks), parts: partsLeft(checks.drafts), look: () => look(checks) });
  return null;
}
