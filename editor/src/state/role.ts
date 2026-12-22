/** What the server lets an account do. The rules live in `gesso-core/src/roles.rs`. */
export type Permission =
  | 'edit'
  | 'comment'
  | 'publish'
  | 'approve'
  | 'manageSchema'
  | 'manageAppearance'
  | 'delete'
  | 'purge'
  | 'manageTeam'
  | 'manageSettings'
  | 'bypassApproval';

/** Ask for a permission, never for a role. Unknown accounts may do nothing. */
export function can(permission: Permission): boolean {
  return !!globalThis.__gesso?.permissions.includes(permission);
}

export const canEdit = () => can('edit');
