import { t } from '../words';

export type Role = 'owner' | 'editor' | 'contributor' | 'reviewer' | 'viewer';

/** Roles that an invitation can grant, from least to most access. */
export type InviteRole = Exclude<Role, 'owner'>;

export const INVITE_ROLES: readonly { role: InviteRole; label: string; detail: string }[] = [
  { role: 'viewer', label: t('auth.roles.viewer'), detail: t('auth.roles.read_only') },
  { role: 'reviewer', label: t('auth.roles.reviewer'), detail: t('auth.roles.comment_and_approve') },
  { role: 'contributor', label: t('auth.roles.contributor'), detail: t('auth.roles.edit_and_submit_for_review') },
  { role: 'editor', label: t('auth.roles.editor'), detail: t('auth.roles.edit_publish_and_approve') },
];

export function roleLabel(role: string): string {
  return role === 'owner' ? t('auth.roles.owner') : (INVITE_ROLES.find((known) => known.role === role)?.label ?? role);
}

const AS: Record<Role, string> = {
  viewer: t('auth.roles.as_viewer'), reviewer: t('auth.roles.as_reviewer'), contributor: t('auth.roles.as_contributor'),
  editor: t('auth.roles.as_editor'), owner: t('auth.roles.as_owner'),
};
/** Who invites to what, in one sentence. */
export const invitedAs = ({ site, sender, role }: { site: string | null; sender: string | null; role: Role }): string =>
  t('auth.AuthGate.invites_you', { sender: sender ?? t('auth.AuthGate.somebody'), site: site ?? t('auth.AuthGate.a_site'), role: AS[role] });

export function isInviteRole(value: string): value is InviteRole {
  return INVITE_ROLES.some((known) => known.role === value);
}
