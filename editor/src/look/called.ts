import own from 'virtual:look-words';

/**
 * A name that every site has (design.json, theme-fonts.json) in the language of the editor.
 * What is stored has the English one, because people with another language work on the same site.
 */
export const called = (english: string): string => (Object.hasOwn(own, english) ? own[english] : english);

/** The names of a site as they are read. One that somebody gave is as they wrote it. */
export const inOwn = <T extends { name: string; builtIn: boolean }>(all: T[]): T[] => all.map((one) => (one.builtIn ? { ...one, name: called(one.name) } : one));
