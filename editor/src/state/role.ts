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
  | 'bypassApproval'
  /** Read what visitors sent with forms. */
  | 'messages'
  /** Change how the site looks and how its content is built. Decided for each editor. */
  | 'design';

/** Ask for a permission, never for a role. Unknown accounts may do nothing. */
export function can(permission: Permission): boolean {
  return !!globalThis.__gesso?.permissions.includes(permission);
}

/** Whether the role is for the whole site. What is about all of it is not shown to others. */
export const everywhere = () => !globalThis.__gesso?.places;

/** A new page needs a folder that they work on. */
export const addsPages = () => can('edit') && (everywhere() || !!globalThis.__gesso?.places?.some(({ kind }) => kind === 'folder'));

export const canEdit = () => can('edit');
