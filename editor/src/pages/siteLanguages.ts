/** Languages that a site is often in. Any other has a code. */
export const SITE_LANGUAGES = [
  'en', 'en-GB', 'en-US', 'ar', 'cs', 'da', 'de', 'el', 'es', 'es-MX', 'fi', 'fr', 'he', 'hi', 'hu', 'id', 'it', 'ja',
  'ko', 'nl', 'no', 'pl', 'pt', 'pt-BR', 'ro', 'ru', 'sv', 'tr', 'uk', 'vi', 'zh-Hans', 'zh-Hant',
];
const names = new Intl.DisplayNames(undefined, { type: 'language' });
export function languageName(tag: string): string {
  try {
    return names.of(tag) ?? tag;
  } catch {
    return tag;
  }
}
