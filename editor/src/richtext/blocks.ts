import { setBlockType } from 'prosemirror-commands';
import type { Command } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { insertRule, insertTable, setBlock, toggleList, toggleQuote } from './commands';
import { schema } from './schema';
import type { Block } from './slash';

const { nodes: n } = schema;

/** What the editor's own surroundings can do for a block. */
export type Asks = {
  upload: (() => void) | null;
  library: (() => void) | null;
  embed: () => void;
};

/** Everything the slash menu and the insert menu offer. */
export function blocksFor({ upload, library, embed }: Asks): Block[] {
  const run = (command: Command) => (view: EditorView) => void command(view.state, view.dispatch, view);
  const block = (id: string, title: string, hint: string, words: string, icon: string, action: (view: EditorView) => void): Block => ({
    id, title, hint, words, icon, run: action,
  });
  return [
    block('text', 'Text', 'Plain paragraph', 'paragraph normal', 'text', run(setBlock(n.paragraph))),
    block('h2', 'Heading', 'Starts a section', 'title h1 h2 large', 'H2', run(setBlockType(n.heading, { level: 2 }))),
    block('h3', 'Subheading', 'Inside a section', 'heading h3 medium', 'H3', run(setBlockType(n.heading, { level: 3 }))),
    block('h4', 'Small heading', 'Inside a subsection', 'h4', 'H4', run(setBlockType(n.heading, { level: 4 }))),
    block('bullets', 'Bulleted list', 'In any order', 'bullets unordered ul points', 'bullets', run(toggleList('bullets'))),
    block('numbers', 'Numbered list', 'Step by step', 'ordered ol steps', 'numbers', run(toggleList('numbers'))),
    block('tasks', 'Task list', 'With checkboxes', 'todo checklist checkbox', 'tasks', run(toggleList('tasks'))),
    block('quote', 'Quote', 'Someone else’s words', 'blockquote citation', 'quote', run(toggleQuote())),
    ...(upload ? [block('image', 'Image', 'Upload from this device', 'picture photo upload', 'image', upload)] : []),
    ...(library ? [block('library', 'Image from library', 'Already uploaded', 'media picture photo', 'library', library)] : []),
    block('table', 'Table', 'Rows and columns', 'grid', 'table', run(insertTable())),
    block('code', 'Code block', 'Keeps every space', 'pre snippet program', 'codeblock', run(setBlockType(n.code_block))),
    block('embed', 'Embed', 'YouTube, Vimeo, Google Maps, Calendly', 'video map calendar iframe', 'embed', embed),
    block('divider', 'Divider', 'A line across', 'horizontal rule hr separator', 'divider', run(insertRule)),
  ];
}
