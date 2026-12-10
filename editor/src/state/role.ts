export type Role = 'owner' | 'editor' | 'viewer';

export function isRole(v: unknown): v is Role {
  return v === 'owner' || v === 'editor' || v === 'viewer';
}

/** Viewers cannot change the document. Missing/unknown role fails closed. */
export function canEdit(): boolean {
  const r = globalThis.__gesso?.role;
  return r === 'owner' || r === 'editor';
}
