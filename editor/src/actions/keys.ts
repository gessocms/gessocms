import { t } from '../words';

const NAMES: Record<string, string> = {
  arrowup: '↑', arrowdown: '↓', arrowleft: '←', arrowright: '→', enter: t('actions.keys.enter'), escape: t('actions.keys.esc'), delete: t('actions.keys.delete'), backspace: t('actions.keys.backspace'), tab: t('actions.keys.tab'), contextmenu: t('actions.keys.menu'), 'f10': 'F10', '-': '−',
};

/** Whether this is a computer with a Command key. */
export const isMac = (platform = navigator.platform): boolean => /^(Mac|iP)/.test(platform);

/** A combination of keys as it is printed on them: `⌘⌥C`, or `Ctrl+Alt+C`. */
export function keysText(keys: string, mac = isMac()): string {
  const parts = keys.split(/\+(?=.)/).map((key) => {
    if (key === 'mod') return mac ? '⌘' : t('actions.keys.ctrl');
    if (key === 'alt') return mac ? '⌥' : t('actions.keys.alt');
    if (key === 'shift') return mac ? '⇧' : t('actions.keys.shift');
    return NAMES[key] ?? key.toUpperCase();
  });
  return parts.join(mac ? '' : '+');
}
