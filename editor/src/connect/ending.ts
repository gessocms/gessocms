/** Words for screens that sign out sessions. Apps and keys of a person can go with them. */
/** The AI apps and keys of a person: those that work, and those that stopped because the role needs two-step sign-in. */
export interface Has { connections?: number; stoppedConnections?: number }

const some = (count: number) => count === 1 ? '1 AI app or key' : `${count} AI apps and keys`;
export const total = (has: Has): number => (has.connections ?? 0) + (has.stoppedConnections ?? 0);
export const ending = {
  label: (has: Has) => `Also disconnect my ${some(total(has))}`,
  /** For lists, where it is not said yet what the box goes with. */
  withPasskey: (has: Has) => `When I remove a passkey, also disconnect my ${some(total(has))}`,
  withSession: (has: Has) => `When I sign out a session, also disconnect my ${some(total(has))}`,
  /** `turningOn`: this step turns on what the stopped ones wait for. */
  hint: ({ connections: works = 0, stoppedConnections: stopped = 0 }: Has, turningOn?: boolean) => [
    works && 'They have access of their own and keep it unless you disconnect them here.',
    stopped && `${works ? `${stopped} of them` : some(stopped)} stopped because your role needs two-step sign-in. ` + (turningOn
      ? 'They work again once it is on, unless you disconnect them here. An app may ask you to connect it again.'
      : 'Connect them again to use them.'),
  ].filter(Boolean).join(' '),
  /** Added to the question before a passkey goes or sessions end. */
  question: (has: Has, end: boolean) => !total(has) ? ''
    : end ? ` Your ${some(total(has))} will be disconnected too.`
    : has.connections ? ` Your ${some(has.connections)} will keep access.` : '',
  /** Added to the answer afterwards. */
  done: (has: Has, end: boolean) => !total(has) || !end ? '' : ` Your ${some(total(has))} ${total(has) === 1 ? 'was' : 'were'} disconnected.`,
};
