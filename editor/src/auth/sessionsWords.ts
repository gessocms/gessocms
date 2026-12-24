/** Every text about the devices of an account and new browsers. */

export const DEVICES = {
  title: 'Devices',
  intro: 'Everywhere you are signed in. Names of browsers and devices are approximate.',
  current: 'This session',
  signedIn: { '': 'Signed in', password: 'Signed in with a password', passkey: 'Signed in with a passkey', sso: 'Signed in with your identity provider' } as Record<string, string>,
  used: 'Last used',
  usedNow: 'In use now',
  ends: 'Ends on',
  signOut: 'Sign out session',
  confirmOne: (label: string) => `Sign out this session on ${label}?`,
  others: 'Sign out other sessions',
  confirmOthers: 'Sign out every other session for this account?',
  everywhere: 'Sign out everywhere',
  confirmEverywhere: 'Sign out everywhere, here too? You will need to sign in again.',
  oneEnded: 'Session signed out.',
  othersEnded: 'Other sessions signed out.',
  failed: 'Couldn’t save the change. Check your connection and try again.',
  stale: 'Reopen your account to refresh this list.',
  back: 'Back to account',
};

export const NEW_BROWSER = {
  label: 'Notice',
  ask: (label: string, at: string) => `Your account was used in a new browser: ${label}, ${at}. Was this you?`,
  mine: 'Yes, it was me',
  notMine: 'No, sign it out',
  ended: 'It is signed out, and AI apps and keys of your account are disconnected. Choose a new password now: whoever it was may know the old one.',
  close: 'Close',
  failed: 'That didn’t work. Try again.',
};
