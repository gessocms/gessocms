/** The few words of the bar that history and reviews share. Change them here. */
export const bar = {
  history: 'History',
  /** The one button of its kind. */
  back: 'Back to what is live',
  send: 'Send for review',
  look: 'Review',
  /** While a publish can still be taken back before the host has it. */
  host: (seconds: number) => (seconds > 1 ? `Your host gets it in ${seconds} seconds.` : 'Your host gets it now.'),
};
