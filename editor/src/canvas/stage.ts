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
  /** The same, with an answer. */
  ask(what: string, more?: Record<string, unknown>): Promise<Record<string, unknown>>;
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
  | { what: 'again' | 'copy' | 'up' | 'down' | 'remove' | 'picture' | 'describe' | 'part' | 'ai'; id: string }
  /** `instead`: in the place of an empty text. `search`: with the cursor where somebody types what to add. */
  | { what: 'add'; id: string | null; above?: boolean; instead?: boolean; search?: boolean }
  | { what: 'section'; id: string | null }
  /** Open an item, by its own id. */
  | { what: 'post'; item: string }
  /** The answer to `gesso:where`. */
  | { what: 'at'; id: string; x: number; y: number; width: number; height: number }
  | { what: 'move'; id: string; parent: string; index: number }
  | { what: 'cut'; id: string }
  | { what: 'paste'; id: string | null; html: string }
  | { what: 'files'; id: string | null; files: File[] }
  | Craft;

/** What the tools for building ask for. The canvas and `actions.tsx` do it. */
export type Craft =
  /** The menu of a block at a point, or what one button of its bar offers. */
  | { what: 'menu'; id: string; x: number; y: number; part?: 'turn' | 'align'; /** The point is in the window, not on the canvas. */ outside?: boolean }
  | { what: 'key'; keys: string }
  /** These blocks are chosen. The first is the one with the tools. */
  | { what: 'also'; ids: string[] }
  /** Styles of a block at the width that is shown, by their bare names. */
  | { what: 'style'; id: string; writes: { prop: string; value: string }[] }
  | { what: 'zoom'; by: 1 | -1 }
  | { what: 'copied'; html: string }
  /** The tools have come and want to know what is chosen. */
  | { what: 'bench' };
