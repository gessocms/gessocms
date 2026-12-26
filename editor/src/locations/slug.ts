/** Whether another page of the location has the address of this one. */
export const isAddressHeld = (pages: { slug: string }[], at: number): boolean =>
  pages.some((page, other) => other !== at && page.slug === pages[at].slug);
