/** Every text about the sessions of a member, on the team screen. */

export const MEMBER = {
  signOut: 'Sign out everywhere',
  hint: (name: string) => `Lost a laptop, or left the team? End every session of ${name} without changing how they sign in.`,
  ended: (n: number) => (n ? `${n} ${n === 1 ? 'session' : 'sessions'} ended.` : 'There was no session to end.'),
  rules: 'Sessions and identity provider',
  reset: (name: string) => `Make a one-time link that lets ${name} choose a new password. Nothing changes until it is used. Then every device of this account is signed out.`,
  /** A password alone opens nothing while the provider is required. */
  resetWith: (name: string, it: string) => `Make a one-time link that lets ${name} connect ${it} to this account. Owners who may use a password can choose a new one instead. Nothing changes until it is used. Then the old password stops working and every device is signed out.`,
  remove: (name: string) => `Permanently remove ${name} and their sign-in credentials?`,
  keptOut: 'They can’t come back with the identity provider until an owner lets them in again under Sessions and identity provider.',
  byGroup: 'Their role comes from a group at the identity provider. At their next sign-in they get that role again, so change the group there too.',
  failed: 'Couldn’t load this. Try again.',
};
