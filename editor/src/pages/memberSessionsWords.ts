/** Every text about the sessions of a member, on the team screen. */

export const MEMBER = {
  signOut: 'Sign out everywhere',
  hint: (name: string) => `Lost a laptop, or left the team? End every session of ${name} without changing how they sign in.`,
  ended: (n: number) => (n ? `${n} ${n === 1 ? 'session' : 'sessions'} ended.` : 'There was no session to end.'),
  rules: 'Sessions and identity provider',
  failed: 'Couldn’t load this. Try again.',
};
