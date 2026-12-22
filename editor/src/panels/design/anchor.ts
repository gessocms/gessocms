/** What a menu opens beside, in the coordinates of the window. */
export interface Anchor { left: number; top: number; bottom: number }

export const anchorOf = (el: Element): Anchor => {
  const { left, top, bottom } = el.getBoundingClientRect();
  return { left, top, bottom };
};
