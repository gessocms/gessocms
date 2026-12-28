import type { LiveState } from '../pages/api';
import type { Along, Finding } from './checks';
import type { Standing } from '../state/types';

/** What the server says after something went online, came back or left. */
export interface Done {
  /** `ok` when visitors see it; `building` while the server is still at it. */
  staticExport: LiveState;
  error: string | null;
  path: string | null;
  url: string | null;
  /** What shows it: `url` once that address leads here, `path` until then. */
  open?: string | null;
  standing?: Standing;
  /** The version that is online now. */
  version?: string | null;
  /** There is an older version that can take its place. */
  canPutBack?: boolean;
  /** Nobody but this computer can open the site. */
  onlyHere?: boolean;
  /** When the host fetches it. Absent without one. */
  hostGetsItAt?: number | null;
}

export interface With {
  /** What was shown, as the checks name it. */
  seen?: string;
  /** Drafts that go out in the same step. */
  also?: Along[];
  /** Put the page at the end of the menu. */
  menu?: boolean;
  /** Lead to the other languages from the header. */
  languages?: boolean;
}

/** What is about to be published, for everything that both pages and items need. */
export interface Subject {
  kind: 'page' | 'item';
  id: string;
  /** What sentences call it, such as `page` or `recipe`. */
  one: string;
  name: string;
  /** It is a layout, and no page of its own. */
  layout?: boolean;
  /** It is a shared part: it changes the pages that show it. */
  part?: boolean;
  siteId?: string;
  /** Its publication date, while that is still to come: publishing puts it online then. */
  due?: string;
  /** Wait until the server has every edit. */
  flush(): Promise<void>;
  /** Take over what the server has now. */
  refresh(): Promise<void>;
  publish(what: With, headers?: Record<string, string>): Promise<Done>;
  /** Make the draft what visitors see. */
  backToLive?(): Promise<void>;
}

/** When it goes online by itself, if publishing planned it instead. */
export const plannedFor = ({ standing }: Done): string | undefined =>
  standing?.pending === 'planned' ? standing.goesLiveAt ?? undefined : undefined;

/** Ways to mend a finding without leaving. */
export interface Mending {
  /** The site, for what is settled on another screen of it. */
  site?: string;
  /** Show the place. `false`: there is none on this screen. */
  reveal(finding: Finding): void;
  /** Whether this screen has the place. */
  has(finding: Finding): boolean;
  /** The picture that has no description, and a way to give it one. */
  picture?(finding: Finding): { src: string; save(text: string): Promise<void> } | undefined;
  /** Open the name, the short description and sharing. */
  google?(): void;
}
