/** Keys that do something with the page or a block, wherever the focus is. What each of them does is in actions/list.ts. */
type Key = Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>;

/** `mod+alt+c`, the same on every system and keyboard. With Alt a key can write another letter, so its place counts. */
export function combo({ key, code, metaKey, ctrlKey, altKey, shiftKey }: Key): string {
  const name = (altKey ? code.replace(/^(Key|Digit)/, '') : key).toLowerCase();
  // Shift is part of a sign such as `?`, which needs it on one keyboard and not on the next.
  const shift = shiftKey && (name.length > 1 || /[a-z]/.test(name));
  return (metaKey || ctrlKey ? 'mod+' : '') + (altKey ? 'alt+' : '') + (shift ? 'shift+' : '') + name;
}

/** While somebody types in a field, and in every other place. */
const ALWAYS = ['mod+k', 'mod+s'];
const PAGE = [...ALWAYS, '?', '/', 'mod+.', 'mod+alt+1', 'mod+alt+2', 'mod+alt+3', 'mod+alt+enter'];
/** For whoever builds. */
const BUILD = ['mod+g', 'mod+shift+g', 'mod+alt+c', 'mod+alt+v', 'mod+a', 'shift+arrowup', 'shift+arrowdown', 'shift+f10', 'contextmenu', '+', '-', '0', '1'];
/** In the list of layers. On the canvas hands.ts does this itself. */
const LAYER = ['delete', 'backspace', 'mod+d', 'enter', 'escape', 'mod+c', 'mod+x'];

/** The combination of keys when it is one of ours here. */
export function ours(e: KeyboardEvent, place: 'field' | 'page' | 'layer', build: boolean): string | undefined {
  if (e.isComposing || e.defaultPrevented || e.getModifierState?.('AltGraph')) return;
  const keys = combo(e);
  return (place === 'field' ? ALWAYS : [...PAGE, ...(build ? BUILD : []), ...(place === 'layer' ? LAYER : [])]).includes(keys) ? keys : undefined;
}
