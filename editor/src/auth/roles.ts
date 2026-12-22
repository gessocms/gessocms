export type Role = 'owner' | 'editor' | 'contributor' | 'reviewer' | 'viewer';

/** Roles that an invitation can grant, from least to most access. */
export type InviteRole = Exclude<Role, 'owner'>;

export const INVITE_ROLES: readonly { role: InviteRole; label: string; detail: string }[] = [
  { role: 'viewer', label: 'Viewer', detail: 'Read only' },
  { role: 'reviewer', label: 'Reviewer', detail: 'Comment and approve, cannot edit' },
  { role: 'contributor', label: 'Contributor', detail: 'Edit drafts and send them for review' },
  { role: 'editor', label: 'Editor', detail: 'Edit, publish and approve' },
];

export function roleLabel(role: string): string {
  return role === 'owner' ? 'Owner' : (INVITE_ROLES.find((known) => known.role === role)?.label ?? role);
}

export function isInviteRole(value: string): value is InviteRole {
  return INVITE_ROLES.some((known) => known.role === value);
}
