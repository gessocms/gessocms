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

export function isInviteRole(value: string): value is InviteRole {
  return INVITE_ROLES.some((known) => known.role === value);
}
