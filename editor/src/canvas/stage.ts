import type { Node } from '../state/types';

/** What the canvas lends to the tools for whole blocks (hands.ts), which come on demand. */
export interface Stage {
  page: HTMLElement;
  /** Fixed over the page. It takes no pointer, only what is put in it does. */
  ui: HTMLElement;
  now(): {
    tree: Node | null;
    id: string | null;
    /** In formatted text, which has tools of its own, in a line, or not at all. */
    writing: '' | 'line' | 'text';
    editable: boolean;
    design: boolean;
    /** This person has set up an AI. */
    ai: boolean;
    /** In Edit, where a click on words begins to write. */
    direct: boolean;
  };
  /** The element of a block. Of the selected one, the copy that was clicked. */
  find(id: string): Element | null;
  at(target: EventTarget | null): string | null;
  box(el: Element): DOMRect;
  /** The frame around the selected block as it is drawn. */
  framed(el: Element): DOMRect;
  /** The item whose values the selected block shows in a list, and what such an item is called. */
  from(): { item: string; one: string } | null;
  pick(id: string): void;
  write(id: string): void;
  /** Ask the editor around the canvas to do it. */
  send(act: Act): void;
}

export interface Hands {
  /** Another tree is on the page, or it may no longer be changed. */
  changed(): void;
  /** Something moved, or something else is selected. */
  paint(): void;
  /** The keyboard goes from block to block again. */
  focus(): void;
}

/** What somebody asks for with a block. `act.tsx` does it. */
export type Act =
  | { what: 'again' | 'copy' | 'up' | 'down' | 'remove' | 'add' | 'picture' | 'describe' | 'part' | 'ai'; id: string }
  /** Open an item, by its own id. */
  | { what: 'post'; item: string }
  /** The answer to `gesso:where`. */
  | { what: 'at'; id: string; x: number; y: number; width: number; height: number }
  | { what: 'move'; id: string; parent: string; index: number }
  | { what: 'cut'; id: string }
  | { what: 'paste'; id: string | null; html: string }
  | { what: 'files'; id: string | null; files: File[] };
