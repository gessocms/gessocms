export function isDocUndoTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  if (el.closest('[data-doc-input]')) return true;
  if (el.isContentEditable || el.closest('[contenteditable="true"]')) return false;
  return !/INPUT|TEXTAREA|SELECT/.test(el.tagName);
}

/** Ctrl/Cmd+Z and Shift+Z. Used by Shell so undo works before edit.js loads. */
export function handleDocZ(e: KeyboardEvent, actions: { undo(): void; redo(): void }): boolean {
  if (!(e.metaKey || e.ctrlKey) || e.key.toLowerCase() !== 'z' || !isDocUndoTarget(e.target)) return false;
  e.preventDefault();
  e.shiftKey ? actions.redo() : actions.undo();
  return true;
}

export function handleDocKey(e: KeyboardEvent, actions: { undo(): void; redo(): void }): boolean {
  if (handleDocZ(e, actions)) return true;
  if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.key.toLowerCase() !== 'y' || !isDocUndoTarget(e.target)) return false;
  e.preventDefault();
  actions.redo();
  return true;
}
