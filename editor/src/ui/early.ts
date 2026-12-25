/** Keep what somebody types before the field for it is there. The answer hands it over, and stops. */
export function keepTyping(): () => string {
  let text = '';
  const keep = (event: KeyboardEvent) => {
    if (event.key.length > 1 || event.metaKey || event.ctrlKey) return;
    // It is meant for the field, not for the shortcuts of the screen.
    event.preventDefault();
    event.stopImmediatePropagation();
    text += event.key;
  };
  addEventListener('keydown', keep, true);
  return () => {
    removeEventListener('keydown', keep, true);
    return text;
  };
}
