/** Words about AI apps on other screens. Apart from the rest, which only the screens of this feature load. */
export const APP_CONNECTED = 'New app connected to your account';
export const KEY_MADE = 'New key for an AI app or script on your account';

const some = (count: number) => count === 1 ? '1 AI app or key' : `${count} AI apps and keys`;
export const ending = {
  label: (count: number) => `Also disconnect my ${some(count)}`,
  withPasskey: (count: number) => `When I remove a passkey, also disconnect my ${some(count)}`,
  hint: 'They have access of their own and keep it unless you disconnect them here.',
  /** Added to the question before a passkey goes or other sessions end. */
  question: (count: number, end: boolean) => !count ? '' : end ? ` Your ${some(count)} will be disconnected too.` : ` Your ${some(count)} will keep access.`,
};
