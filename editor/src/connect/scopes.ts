export type Scope = 'content:read' | 'content:write' | 'content:publish' | 'media:read' | 'media:write'
  | 'schema:read' | 'schema:write' | 'forms:read' | 'site:read' | 'site:write' | 'site:design';

/** What a key can be given on this server. */
export interface Offer {
  scope: Scope;
  /** The role of the person has it. */
  allowed: boolean;
  /** It can be cut down to some collections. */
  fitsCollections: boolean;
}

export interface ApiKey {
  id: string;
  name: string;
  person: string;
  mine: boolean;
  scopes: Scope[];
  /** Of those, what the role of the person does not allow any more. */
  without: Scope[];
  collections: string[] | null;
  createdAt: number;
  lastUsedAt: number | null;
  endsAt: number | null;
  stopped: boolean;
}

export interface ApiKeyList {
  address: string;
  scopes: Offer[];
  collections: { id: string; name: string }[];
  keys: ApiKey[];
}

/** What a site that shows content needs, as far as the person has it. */
const FIRST: Scope[] = ['content:read', 'media:read', 'schema:read'];

export const suggested = (offers: Offer[]): Scope[] => offers.filter(({ scope, allowed }) => allowed && FIRST.includes(scope)).map(({ scope }) => scope);

/** Whether the box can be ticked, for a key of the whole site or of `some` collections. */
export const canHave = (offer: Offer, some: boolean): boolean => offer.allowed && (!some || offer.fitsCollections);

/** What stays ticked when a key becomes one for some collections. */
export const kept = (chosen: Scope[], offers: Offer[], some: boolean): Scope[] =>
  chosen.filter((scope) => offers.some((offer) => offer.scope === scope && canHave(offer, some)));

export const toggled = <T>(list: T[], one: T): T[] => list.includes(one) ? list.filter((other) => other !== one) : [...list, one];
