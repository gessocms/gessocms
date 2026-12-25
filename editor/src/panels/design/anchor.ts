/** What a menu opens beside, in the coordinates of the window. With `right` it leaves all of it to be seen, where there is room. */
export interface Anchor { left: number; top: number; bottom: number; right?: number }

export const anchorOf = (el: Element): Anchor => {
  const { left, top, bottom } = el.getBoundingClientRect();
  return { left, top, bottom };
};
