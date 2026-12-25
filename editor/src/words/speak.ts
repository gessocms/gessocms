import { LANGUAGES, type Language } from './languages';

/** What this build is in. */
export const LANGUAGE = import.meta.env.LANGUAGE;

/** Opens the editor in another language from now on, on this browser. The server reads the cookie (editor_assets.rs). */
export function speak(language: Language, address?: string): void {
  document.cookie = `gesso_language=${language}; path=/editor; max-age=31536000; samesite=lax${location.protocol === 'https:' ? '; secure' : ''}`;
  if (address) location.assign(address);
  else location.reload();
}

/** One that the browser asks for and this build is not in. For a page that somebody cannot read yet. */
export function asked(wanted: readonly string[] = navigator.languages): (typeof LANGUAGES)[number] | undefined {
  const main = (tag: string) => tag.split('-')[0];
  const first = wanted.map((tag) => LANGUAGES.find((one) => main(one.tag) === main(tag))).find((one) => one);
  return first?.tag === LANGUAGE ? undefined : first;
}
