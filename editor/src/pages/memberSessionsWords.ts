/** Every text about the sessions of a member, on the team screen. */

export const MEMBER = {
  signOut: 'Sign out everywhere',
  hint: (name: string) => `Lost a laptop, or left the team? End every session of ${name}, disconnect their AI apps and keys, and end reset links they made. How they sign in does not change.`,
  ended: (n: number) => (n ? `${n} ${n === 1 ? 'session' : 'sessions'} ended.` : 'There was no session to end.'),
  rules: 'Sessions and identity provider',
  reset: (name: string) => `Make a one-time link that lets ${name} choose a new password. Nothing changes until it is used. Then every device of this account is signed out, and its AI apps and keys are disconnected.`,
  /** A password alone opens nothing while the provider is required. */
  resetWith: (name: string, it: string) => `Make a one-time link that lets ${name} connect ${it} to this account. Owners who may use a password can choose a new one instead. Nothing changes until it is used. Then the old password stops working, every device is signed out, and AI apps and keys are disconnected.`,
  remove: (name: string) => `Permanently remove ${name} and their sign-in credentials?`,
  keptOut: 'They stay out, also with an identity provider, until an owner invites them or lets them in again under Sessions and identity provider.',
  /** There is nothing to compare somebody at a provider with. */
  unknown: 'Gesso has no email address of them, so it may not recognize them at a provider.',
  /** Said before the removal: afterwards that way is still open. */
  borrowed: (name: string, other: string) => `The sign-in ${name} has or had at the provider opens the account of ${other}. Removing ${name} does not change that: ask ${other} to disconnect it, or remove that account too.`,
  shared: (name: string, other: string) => `${other} has the same email address as ${name}, here or at the provider, and stays a member.`,
  open: 'Open invitations and reset links end too, because one of them could be theirs.',
  /** On the row of whoever it lets in. Without a name it was made on the server. */
  link: (r: OpenReset, until: string) => `Open reset link${r.by ? ' by ' + r.by : ', made on the server'}${r.removesTwoFactor ? ', also turns off two-step sign-in' : ''} · Expires ${until}`,
  endLink: 'End link',
  endLinkOf: (name: string) => 'End the reset link of ' + name,
  linkGone: 'Whoever has the link cannot use it any more. How they sign in does not change.',
  linkEnded: 'Reset link ended.',
  byGroup: 'Their role comes from a group at the identity provider. As long as that group gives a role here, it decides again at their next sign-in with the provider, so change the group there too.',
  fromGroup: (role: string) => `${role}, by group`,
  failed: 'Couldn’t load this. Try again.',
};

/** Another member with an ID or address of this one. */
/** A link that opens the account of a member. */
export interface OpenReset { by: string | null; removesTwoFactor: boolean; expiresAt: number }

export interface Tie { name: string; how: string }

/** What an owner reads before somebody is removed. */
export const removal = (m: { name: string; email?: string | null; hasAddress?: boolean; ties?: Tie[] }, openLinks: boolean) =>
  [MEMBER.remove(m.name), MEMBER.keptOut, !m.email && !m.hasAddress && MEMBER.unknown,
    ...(m.ties ?? []).map((t) => (t.how === 'account' ? MEMBER.borrowed : MEMBER.shared)(m.name, t.name)), openLinks && MEMBER.open].filter(Boolean).join(' ');
