/** Every text about signing in with an identity provider. */

/** What `?sso=` says after the way back from the provider. `it` is the provider's name. */
const REASONS: Record<string, (it: string) => string> = {
  again: (it) => `That sign-in had expired or was already used. Try again with ${it}.`,
  wait: () => 'Too many attempts. Wait a moment and try again.',
  canceled: (it) => `${it} didn’t sign you in. Try again when you’re ready.`,
  unreachable: (it) => `${it} didn’t answer. Try again in a moment.`,
  busy: () => 'This site is still looking up other addresses. Try again in a moment.',
  failed: (it) => `Gesso couldn’t accept the answer from ${it}. An owner finds the reason under Audit log.`,
  'no-account': (it) => `There’s no account here for you yet. Ask an owner of this site for an invitation, then choose ${it} in it.`,
  'no-group': (it) => `None of your groups at ${it} has access to this site. Ask the person who manages them.`,
  unconfirmed: (it) => `${it} didn’t say that your email address is yours, so it can’t be used to let you in. Confirm it there, or ask an owner of this site for an invitation.`,
  removed: () => 'An owner of this site removed your access. Ask an owner to let you in again.',
  'known-address': (it) => `An account with your email address exists already. Sign in the way you did before, then connect ${it} in your account settings.`,
  invite: () => 'This invitation was used already or has expired. Ask the owner for a new one.',
  reset: () => 'This reset link was used already or has expired. Ask an owner for a new one.',
  'reset-app': () => 'This account uses an authenticator app. Ask an owner for a reset link that also turns off two-step sign-in.',
  'reset-password': () => 'This account has to keep a password, so that somebody can always get in. Open the link again and choose a new password.',
  taken: (it) => `This ${it} account is connected to somebody else here. Sign out there first, or choose another account.`,
  'second-step': (it) => `Your role needs a second step, and ${it} didn’t confirm one. Turn it on there and try again.`,
};

export function reasonText(code: string, provider: string): string {
  return (Object.hasOwn(REASONS, code) ? REASONS[code] : REASONS.failed)(provider);
}

export const SSO = {
  someProvider: 'the provider',
  signIn: (it: string) => `Continue with ${it}`,
  join: (it: string) => `Join with ${it}`,
  reset: (it: string) => `Connect ${it} instead`,
  resetHint: 'Then your old password stops working.',
  leaving: 'Opening…',
  other: 'Other ways to sign in',
  otherReset: 'Choose a new password',
  requiredIntro: (it: string) => `People on this site sign in with ${it}.`,
  again: (it: string) => `Sign in with ${it} again and confirm a second step there.`,
  requiredJoin: (it: string) => `Sign in with ${it} to accept your invitation.`,
  requiredReset: (it: string) => `Your link is ready. Connect your account to ${it} to use it. An old password stops working then.`,
  or: 'or',
  cannotStart: 'Couldn’t open the sign-in page of the provider. Try again.',
  accountTitle: (it: string) => `Sign in with ${it}`,
  connectedAs: (email: string) => `Connected as ${email}.`,
  connected: 'Connected.',
  notConnected: (it: string) => `Connect ${it} to sign in with it from now on.`,
  onlyWay: 'This is your only way to sign in, so it stays connected.',
  confirmPassword: 'Current password',
  connect: 'Connect',
  connectPasskey: 'Confirm with a passkey and connect',
  disconnect: 'Disconnect',
  confirmDisconnect: (it: string) => `Disconnect ${it}? You will sign in with your password or passkey.`,
  disconnected: 'Disconnected.',
  wrongPassword: 'That password is not correct.',
  canceledPasskey: 'Passkey request canceled or timed out. Please try again.',
  failed: 'That didn’t work. Check your connection and try again.',
  loadFailed: 'Couldn’t load this. Try again.',
  loading: 'Loading…',
  tryAgain: 'Try again',
  back: 'Back to account',
  nowConnected: (it: string) => `Connected. You can sign in with ${it} from now on.`,
};
