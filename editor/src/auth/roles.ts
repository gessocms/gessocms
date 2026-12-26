import { t } from '../words';

/** `custom` is one of the site's own, which has a name beside it. */
export type Role = 'owner' | 'editor' | 'contributor' | 'reviewer' | 'viewer' | 'custom';

/** Roles that an invitation can grant, from least to most access. */
export type InviteRole = Exclude<Role, 'owner' | 'custom'>;

export const INVITE_ROLES: readonly { role: InviteRole; label: string; detail: string }[] = [
  { role: 'viewer', label: t('auth.roles.viewer'), detail: t('auth.roles.read_only') },
  { role: 'reviewer', label: t('auth.roles.reviewer'), detail: t('auth.roles.comment_and_approve') },
  { role: 'contributor', label: t('auth.roles.contributor'), detail: t('auth.roles.edit_and_submit_for_review') },
  { role: 'editor', label: t('auth.roles.editor'), detail: t('auth.roles.edit_publish_and_approve') },
];

export function roleLabel(role: string): string {
  if (role === 'custom') return t('auth.roles.own');
  return role === 'owner' ? t('auth.roles.owner') : (INVITE_ROLES.find((known) => known.role === role)?.label ?? role);
}

const AS: Record<Exclude<Role, 'custom'>, string> = {
  viewer: t('auth.roles.as_viewer'), reviewer: t('auth.roles.as_reviewer'), contributor: t('auth.roles.as_contributor'),
  editor: t('auth.roles.as_editor'), owner: t('auth.roles.as_owner'),
};
/** Who invites to what, in one sentence. */
export const invitedAs = ({ site, sender, role, roleName }: { site: string | null; sender: string | null; role: Role; roleName?: string }): string => {
  const who = sender ?? t('auth.AuthGate.somebody'), where = site ?? t('auth.AuthGate.a_site');
  return role === 'custom'
    ? t('auth.AuthGate.invites_with', { sender: who, site: where, role: roleName ?? '' })
    : t('auth.AuthGate.invites_you', { sender: who, site: where, role: AS[role] });
};
