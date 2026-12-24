/** What people read about who may change the design. Change the words here. */
export const designWords = {
  modes: {
    edit: { name: 'Edit', hint: 'Change words, links and pictures' },
    build: { name: 'Build', hint: 'Change the layout, and what the page shows' },
    ai: { name: 'AI', hint: 'Ask for a suggestion' },
  },
  may: 'May change the design',
  mayHint: 'Colours and fonts, layouts, and what kinds of posts there are. Without it, Gesso does not show those screens.',
  given: (name: string) => `${name} may change the design from now on.`,
  taken: (name: string) => `${name} writes and publishes as before, without the design.`,
  locked: 'This is part of the design',
  ask: 'You write and publish without it. An owner can switch it on for you under Team.',
  /** Beside the role in a list. */
  short: 'with the design',
};
