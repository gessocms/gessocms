import { plainDay, readable } from '../ui/time';
import type { Others } from '../publish/checks';
import type { Person } from '../publish/Ask';
import { plannedText } from '../publish/siteZone';
import { STEPS } from '../imports/steps';
import type { Shown } from '../ui/Frames';
import type { Look, NewChange, Where } from '../locations/model';
import { clock } from '../locations/say';
import { collectionUrl, itemUrl, typeOf, type Field as OfList, type FieldType } from '../collections/model';
import { KIND_OPTIONS, type Field } from './formFields';
import type { ChangeKind } from './approvals';
import { tabUrl } from './settingsTabs';
import { viewUrl } from './views';
import type { RequestSummary } from './requestStatus';
import { t } from '../words';

/** What whoever sent it was shown, besides the differences. */
export interface Seen extends Partial<Look> {
  frames?: Shown[];
  /** The address of the picture that the words are for. */
  picture?: string;
  /** Values that do not survive the new kind of a field. */
  loss?: { lost: number; examples: { title: string; value: string }[] };
  /** Of a change for many locations. */
  change?: { act: NewChange['act']; where: ToWhom; few: string[] | null; from: string | null; until: string | null };
  field?: OfList | null;
  /** The service whose price it is. */
  entry?: string | null;
}

/** Which locations, by name. */
export interface ToWhom { how: Where['how']; names: string[] }

export interface RequestView extends RequestSummary {
  /** Names exactly what is shown here; a decision sends it back. */
  digest: string;
  changes: { path: string; before: unknown; after: unknown }[];
  moreChanges: number;
  /** Text by others that goes online with it, though whoever asks did not write it. */
  waiting: Others[];
  /** Text by others that waits in the draft, where the request writes something else. */
  replaces: { path: string; text: unknown; by: Others[] }[];
  /** The target changed since, so it can no longer be approved. */
  outdated: boolean;
  canApprove: boolean;
  conflict: 'submitted' | 'edited' | 'permission' | 'design' | null;
  /** Besides this person, who cannot, there is nobody who could approve it. */
  nobodyElse?: boolean;
  canDecline: boolean;
  canWithdraw: boolean;
  /** Whom somebody asked. Nobody means everybody who may approve. */
  asked?: Person[];
  look?: Seen | null;
  /** What was sent, for whoever sent it. */
  change?: unknown;
}

const ROWS: Record<string, string> = {
  '': t('pages.requestLogic.everything'),
  title: t('pages.requestLogic.title'),
  name: t('pages.requestLogic.name'),
  slug: t('pages.requestLogic.address'),
  status: t('pages.requestLogic.status'),
  live: t('pages.requestLogic.on_the_live_site'),
  publishedAt: t('pages.requestLogic.published'),
  planned: t('pages.requestLogic.planned_for'),
  trashed: t('pages.requestLogic.in_the_trash'),
  homePage: t('pages.requestLogic.home_page'),
  open: t('pages.requestLogic.accepts_responses'),
  botCheck: t('pages.requestLogic.bot_check'),
  botCheckKey: t('pages.requestLogic.turnstile_site_key'),
  responseLimit: t('pages.requestLogic.maximum_submissions'),
  allowedOrigins: t('pages.requestLogic.allowed_origins'),
  fields: t('pages.requestLogic.fields'),
  items: t('pages.requestLogic.items'),
  publishedItems: t('pages.requestLogic.published_items'),
  lastChange: t('pages.requestLogic.last_change'),
  usedIn: t('pages.requestLogic.used_in'),
  goesOffline: t('pages.requestLogic.goes_offline'),
  fileName: t('pages.requestLogic.file_name'),
  alt: t('pages.requestLogic.description_of_the_picture'),
  captions: t('pages.requestLogic.captions'),
  links: t('pages.requestLogic.menu'),
  languageLinks: t('pages.SiteHeader.links_to_the_other_languages'),
  button: t('pages.requestLogic.button_of_the_header'),
  footer: t('pages.SiteHeader.footer_text'),
  map: t('pages.requestLogic.map'),
  around: t('pages.requestLogic.header_and_footer'),
  few: t('pages.requestLogic.first_at'),
  starts: t('pages.requestLogic.from'),
  ends: t('pages.requestLogic.until'),
  back: t('pages.requestLogic.taken_back'),
  counts: t('pages.requestLogic.counts'),
  own: t('pages.requestLogic.with_something_of_their_own'),
  owner: t('pages.requestLogic.belongs_to'),
  where: t('pages.requestLogic.where'),
  'where.how': t('pages.requestLogic.where'),
  'where.names': t('pages.requestLogic.where'),
  singularName: t('pages.requestLogic.one_of_them'),
  description: t('pages.requestLogic.description'),
  path: t('pages.requestLogic.address'),
  layout: t('pages.requestLogic.layout'),
  titleField: t('pages.requestLogic.field_with_the_title'),
  settings: t('pages.requestLogic.settings'),
  key: t('pages.requestLogic.key'),
  type: t('pages.requestLogic.kind'),
  required: t('pages.requestLogic.needed_to_publish'),
  position: t('pages.requestLogic.place'),
  help: t('pages.requestLogic.help'),
  options: t('pages.requestLogic.options'),
};
const TIMES = ['publishedAt', 'lastChange'];
/** The parts of a request whose lines have names of their own, such as a post or the text of a form. */
const NAMED = ['order', 'says', 'facts', 'pages'];
const OFFER: Record<string, string> = {
  offered: t('pages.requestLogic.offers_it'),
  day: t('pages.requestLogic.from'),
  price: t('pages.requestLogic.price'),
  note: t('pages.requestLogic.sentence'),
};
const HOW: Record<Where['how'], string> = {
  all: t('pages.requestLogic.all_locations'), except: t('pages.requestLogic.all_locations_except'), only: t('pages.requestLogic.only_these_locations'),
};
export const whereText = ({ how, names }: ToWhom): string => (how === 'all' ? HOW.all : `${HOW[how]} ${names.join(', ')}`);
const PAGE: Record<string, string> = {
  online: t('pages.requestLogic.online'), changed: t('pages.requestLogic.online_with_a_draft'), draft: t('pages.requestLogic.not_online'),
};

/** `offers.Haircut · Berlin.price` as the part, the name and the value. A name can have dots. */
function offerOf(path: string): { about: string; what: string } | undefined {
  const last = path.lastIndexOf('.');
  const what = path.slice(last + 1);
  return path.startsWith('offers.') && last > 7 && what in OFFER ? { about: path.slice(7, last), what } : undefined;
}

/** What a changed value is called on screen. The values of an item go by the key of their field. */
export function rowName(path: string): string {
  if (Object.hasOwn(ROWS, path)) return ROWS[path];
  const [part] = path.split('.', 1);
  const rest = path.slice(part.length + 1);
  if (NAMED.includes(part)) return rest;
  if (part === 'plans') return t('pages.requestLogic.plan_of', { name: rest });
  if (part === 'imported' && rest in STEPS) return STEPS[rest as keyof typeof STEPS];
  const offer = offerOf(path);
  if (offer) return `${offer.about}: ${OFFER[offer.what]}`;
  // A line of a list, such as `links.2`.
  const [, list, line] = /^(.+?)\.(\d+)$/.exec(path) ?? [];
  if (list && Object.hasOwn(ROWS, list)) return line === '1' ? ROWS[list] : `${ROWS[list]} (${line})`;
  return path.replace(/^data\./, '');
}

/** Which locations is one thing to read: "Only Coast, Hills", not a line for each word of it. */
export function linesOf(changes: RequestView['changes']): RequestView['changes'] {
  const where = changes.filter(({ path }) => path.startsWith('where.'));
  if (where.length < 2) return changes;
  const side = (of: 'before' | 'after') => {
    const how = where.find(({ path }) => path === 'where.how')?.[of] as Where['how'] | undefined;
    const names = where.flatMap(({ path, [of]: value }) => (path === 'where.how' || value == null ? [] : [String(value)]));
    return [how && HOW[how], names.join(', ')].filter(Boolean).join(' ') || null;
  };
  const first = changes.indexOf(where[0]!);
  return changes.flatMap((change, at) => (at === first ? [{ path: 'where', before: side('before'), after: side('after') }] : where.includes(change) ? [] : [change]));
}

/** A value as a reviewer reads it. */
export function shown(value: unknown, path = ''): string {
  // The location has not said it for itself.
  if (value === null && offerOf(path)?.what === 'offered') return t('pages.requestLogic.as_for_all');
  if (value === null || value === undefined || (Array.isArray(value) && !value.length)) return t('pages.requestLogic.nothing');
  if (value === '') return t('pages.requestLogic.empty');
  if (typeof value === 'boolean') return value ? t('pages.requestLogic.yes') : t('pages.requestLogic.no');
  if (typeof value === 'string' && path === 'planned') return readable(Date.parse(value));
  if (typeof value === 'number' && TIMES.includes(path)) return readable(value);
  if (typeof value === 'string') {
    if (path === 'goesOffline' || path.startsWith('plans.')) return plannedText(value, true);
    if (path === 'starts' || path === 'ends') return clock(value);
    if (path === 'where.how') return HOW[value as Where['how']] ?? value;
    if (path.startsWith('pages.')) return PAGE[value] ?? value;
    if (path === 'type') return typeOf(value as FieldType).name;
    if (offerOf(path)?.what === 'day') return plainDay(value);
  }
  if (Array.isArray(value) && value.every((entry) => typeof entry === 'string')) return value.join(', ');
  if (path === 'fields' && Array.isArray(value)) return (value as Field[]).map(formField).join('\n');
  return typeof value === 'string' ? value : JSON.stringify(value);
}

function formField({ label, kind, required, options }: Field): string {
  const about = [KIND_OPTIONS.find((known) => known.value === kind)?.label ?? kind];
  if (options?.length) about.push(options.join(', '));
  if (required) about.push(t('pages.requestLogic.required'));
  return `${label} (${about.join('; ')})`;
}

type Placed = Pick<RequestView, 'kind' | 'targetId' | 'change'>;
const list = (show: 'fields' | 'settings') => ({ targetId }: Placed) => collectionUrl(targetId, show);
const inLanguage = (of: 'menu' | 'forms') => ({ change }: Placed) =>
  `${tabUrl('Languages')}&${new URLSearchParams({ lang: (change as { lang?: string } | null)?.lang ?? '', of })}`;
/** Where somebody makes such a change, for whoever wants to make it differently. */
const PLACES: Partial<Record<ChangeKind, (view: Placed) => string>> = {
  'item.update': ({ targetId }) => itemUrl(targetId),
  'item.end': ({ targetId }) => itemUrl(targetId),
  'page.end': ({ targetId }) => '?page=' + encodeURIComponent(targetId),
  'item.order': ({ targetId }) => collectionUrl(targetId),
  'menu.words': inLanguage('menu'),
  'form.words': inLanguage('forms'),
  'site.details': () => tabUrl('Site settings'),
  'pages.publish': () => tabUrl('Overview'),
  'import.undo': ({ targetId }) => `${tabUrl('Import')}&import=${encodeURIComponent(targetId)}`,
  'location.change': () => viewUrl('changes'),
  'location.change.back': () => viewUrl('changes'),
  'location.trial': () => viewUrl('changes'),
  'location.trial.end': () => viewUrl('changes'),
  'location.offers': () => viewUrl('services'),
  'location.where': () => viewUrl('services'),
  'location.answer': () => viewUrl('services'),
  'media.describe': () => tabUrl('Media'),
  'appearance.update': () => tabUrl('Themes'),
  'appearance.restore': () => tabUrl('Themes'),
  'collection.update': list('settings'),
  'field.order': list('fields'),
};
export const placeOf = (view: Placed): string | undefined => PLACES[view.kind as ChangeKind]?.(view);

/** Whoever asked for it can say what becomes of it. */
export const isBack = (view: RequestView): boolean => !!view.cameBack && (view.status === 'declined' || view.status === 'stale');

/** Why this person can only look, or what will happen when they approve. */
export function requestHint(view: RequestView): string {
  if (view.status !== 'pending') return '';
  if (view.outdated) return t('pages.requestLogic.what_this_would_change_is');
  if (view.nobodyElse) return t('pages.requestLogic.nobody_else_can_approve_it');
  if (view.conflict === 'edited') return t('pages.requestLogic.you_wrote_in_it_too');
  if (view.conflict === 'submitted') return t('pages.requestLogic.you_sent_this_request_so');
  if (view.conflict === 'design') return t('pages.requestLogic.neither_of_you_may_design');
  if (view.conflict === 'permission') return t('pages.requestLogic.neither_of_you_may_make');
  return view.canApprove ? t('pages.requestLogic.approving_makes_this_change_on') : t('pages.requestLogic.this_request_waits_for_somebody');
}
