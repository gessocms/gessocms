/** Letters, dots and hyphens stay readable. Everything else is escaped. */
export const mailUrl = (mail: string) => 'mailto:' + encodeURIComponent(mail).replace('%40', '@').replaceAll("'", '%27');
/** `+49 (0)221 …` is dialled without that zero. */
export const callUrl = (phone: string) => 'tel:' + (phone.startsWith('+') ? '+' : '') + phone.replace(/^(\+.*?)\(0\)/, '$1').replace(/\D/g, '');
