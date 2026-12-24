import type {
  Choices, CollectionChoice, FieldChoice, Job, JobRow, Note, Plan, PlannedCollection, PlannedField, Progress, Step,
} from './api';

export const count = (n: number, one: string, many = one + 's') => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/** Every export has another name for its things, so these are the ones of this site. */
export const STEPS: Record<Step, string> = {
  collection: 'Collections',
  field: 'Fields',
  file: 'Pictures and files',
  aside: 'Drafts that make room',
  item: 'Entries',
  link: 'References between entries',
  page: 'Pages',
  template: 'Layouts',
  list: 'List pages',
  home: 'Start page',
  redirect: 'Old addresses',
  look: 'Menu and header',
  front: 'Home page',
};

export const ONE: Record<Step, string> = {
  collection: 'Collection',
  field: 'Field',
  file: 'File',
  aside: 'Draft of this site',
  item: 'Entry',
  link: 'Reference',
  page: 'Page',
  template: 'Layout',
  list: 'List page',
  home: 'Start page',
  redirect: 'Old address',
  look: 'Menu',
  front: 'Home page',
};

export const isActive = (job: Pick<JobRow, 'state'>) => ['reading', 'running', 'undoing'].includes(job.state);

export function stateOf(job: Pick<JobRow, 'state' | 'is_undo'>): string {
  switch (job.state) {
    case 'reading': return 'Reading the file';
    case 'review': return 'Waits for you';
    case 'running': return 'Importing';
    case 'undoing': return 'Taking it back';
    case 'cancelled': return job.is_undo ? 'Taken back in part' : 'Cancelled';
    case 'failed': return job.is_undo ? 'Taken back in part' : 'Stopped';
    case 'done': return 'Imported';
    case 'undone': return 'Taken back';
  }
}

/** The look of the state, with the colors of the page list. */
export function toneOf(job: Pick<JobRow, 'state'>): string {
  if (job.state === 'done') return 'published';
  return ['review', 'cancelled', 'failed'].includes(job.state) ? 'changed' : 'draft';
}

/** Entries of a step that need no more work. */
export const settled = (step: Progress, undoing: boolean) => (undoing ? step.total - step.done : step.total - step.pending);

/** How far a job is, from 0 to 1, and what it works on. */
export function overall(job: Pick<Job, 'progress' | 'state'>): { part: number; step: string } {
  const undoing = job.state === 'undoing';
  const steps = undoing ? [...job.progress].reverse() : job.progress;
  // A file takes longer than anything else.
  const weight = (step: Progress) => (step.step === 'file' ? 10 : 1);
  const published = steps.reduce((sum, step) => sum + step.published, 0);
  const toPublish = steps.reduce((sum, step) => sum + step.to_publish + step.published, 0);
  let all = undoing ? 0 : toPublish;
  let done = undoing ? 0 : published;
  for (const step of steps) {
    all += step.total * weight(step);
    done += settled(step, undoing) * weight(step);
  }
  const next = steps.find((step) => step.step !== 'front' && settled(step, undoing) < step.total);
  return { part: all ? done / all : 0, step: next ? STEPS[next.step] : undoing || !toPublish ? 'Finishing' : 'Putting it online' };
}

/** "7 posts, 2 categories and 3 pages" */
export function found(plan: Plan): string {
  const parts = plan.collections
    .filter((c) => c.counts.total)
    // The names of an export are the plural, in any language. A file has any name.
    .map((c) => (c.counts.total === 1 || c.kind === 'other' ? `${count(c.counts.total, 'entry', 'entries')} in ${c.kind === 'other' ? c.name : c.name.toLowerCase()}`
      : `${c.counts.total.toLocaleString()} ${c.name.toLowerCase()}`));
  if (plan.pages.counts.total) parts.push(count(plan.pages.counts.total, 'page'));
  if (plan.files.total) parts.push(count(plan.files.total, 'file'));
  return listOf(parts) || 'nothing';
}

export function listOf(parts: string[]): string {
  return parts.length < 2 ? (parts[0] ?? '') : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
}

const FORMS = /contact-form|wpcf7|wpforms|gravityform|ninja[-_]form|formidable|forminator|fluentform|caldera|mc4wp|^feedback$/;

/** What stays at the old site, in plain words. The details are further down. */
export function staysBehind(plan: Plan, format: string | null): string[] {
  const out: string[] = [];
  const of = (kind: Note['kind']) => plan.notes.filter((note) => note.kind === kind);
  const names = (list: Note[]) => {
    const all = [...new Set(list.map((note) => note.name))];
    return listOf(all.length > 4 ? [...all.slice(0, 3), `${all.length - 3} more`] : all);
  };
  const codes = [...of('shortcode'), ...of('block').filter((note) => note.name !== 'Elementor')];
  const types = of('content_type').filter((note) => note.name !== 'trash');
  if (plan.comments.total) out.push(`${count(plan.comments.total, 'comment')} by visitors. This site has no comments.`);
  if ([...codes, ...types].some((note) => FORMS.test(note.name))) out.push('Forms, and what people sent with them. Build them again under Forms.');
  if (types.some((note) => note.name.startsWith('shop_'))) out.push('Orders, coupons and other data of the shop.');
  const plugins = codes.filter((note) => !FORMS.test(note.name));
  if (plugins.length) out.push(`What plugins showed inside the text: ${names(plugins)}.`);
  const fields = of('field').filter((note) => note.detail.startsWith('Pages have no'));
  if (fields.length) out.push(`Custom fields of pages: ${names(fields)}. Those of entries come along.`);
  for (const c of plan.collections) {
    const lost = c.target === 'skip' ? [] : c.fields.filter((f) => f.target === 'skip' && f.filled);
    if (lost.length) out.push(`Fields of ${c.name} that go nowhere here: ${listOf(lost.map((f) => f.name))}.`);
  }
  // What is here already shows its files.
  if (plan.files.unused && !plan.known) out.push(`${count(plan.files.unused, 'file')} of the old library that nothing shows.`);
  if (format === 'WordPress') out.push('The theme, plugins and their settings, and the accounts of writers and readers.');
  if (format === 'Ghost') out.push('The theme and its settings, members, newsletters and the accounts of writers.');
  return out;
}

/** "Posts at /posts/ and Events on your page /events/" */
export function listPages(plan: Plan): string {
  return listOf(plan.lists.filter((list) => list.place !== 'taken').map((list) => {
    const name = plan.collections.find((c) => c.source === list.collection)?.name ?? list.collection;
    return `${name} ${typeof list.place === 'object' ? 'on your page' : 'at'} /${list.path}${list.path && '/'}`;
  }));
}

/** The start of the old site, as a suggestion for the new one. Empty for what no visitor could open. */
export function oldAddress(raw: string | null): string {
  try {
    const { protocol, hostname, origin } = new URL(raw ?? '');
    return /^https?:$/.test(protocol) && /\.[a-z]{2,}$/.test(hostname) ? origin.replace(/^http:/, 'https:') : '';
  } catch {
    return '';
  }
}

/** Where a collection goes, as the value of a menu. */
export function targetOf(c: PlannedCollection): string {
  return c.target === 'skip' ? 'skip' : 'existing' in c.target ? `to:${c.target.existing}` : 'new';
}

export function withCollection(choices: Choices, source: string, value: string, route = ''): Choices {
  const choice: CollectionChoice =
    value === 'skip' ? 'skip' : value === 'new' ? { new: { route } } : { existing: value.slice(3) };
  // The fields of another collection are other fields.
  const fields = { ...choices.fields };
  delete fields[source];
  return { ...choices, fields, collections: { ...choices.collections, [source]: choice } };
}

export function fieldTargetOf(f: PlannedField): string {
  return typeof f.target === 'string' ? f.target : 'existing' in f.target ? `to:${f.target.existing.key}` : 'new';
}

export function withField(choices: Choices, collection: string, field: string, value: string): Choices {
  const fields = { ...choices.fields[collection] };
  if (value === 'published') {
    // An entry has one day of publication.
    for (const other in fields) if (fields[other] === value) delete fields[other];
  }
  fields[field] = value === 'skip' || value === 'new' || value === 'published' ? value : { existing: value.slice(3) } satisfies FieldChoice;
  return { ...choices, fields: { ...choices.fields, [collection]: fields } };
}

export function withKind(choices: Choices, collection: string, field: string, kind: string): Choices {
  return { ...choices, kinds: { ...choices.kinds, [collection]: { ...choices.kinds[collection], [field]: kind } } };
}

/** Entries and pages visitors get. Categories, tags and writers come along with them. */
export function goesOnline(plan: Plan): number {
  return plan.collections.reduce((sum, c) => sum + (c.kind === 'terms' || c.kind === 'authors' ? 0 : c.counts.public), plan.pages.counts.public);
}

export function toggled(list: string[], value: string, on: boolean): string[] {
  const rest = list.filter((other) => other !== value);
  return on ? [...rest, value] : rest;
}

const KINDS: Record<string, string> = {
  text: 'Short text',
  longtext: 'Long text',
  richtext: 'Formatted text',
  number: 'Number',
  date: 'Date',
  datetime: 'Date and time',
  bool: 'Yes or no',
  select: 'Choice',
  image: 'Picture',
  gallery: 'Pictures',
  file: 'File',
  url: 'Link',
  email: 'E-mail address',
  color: 'Color',
  ref: 'Another entry',
  multiref: 'Other entries',
  json: 'Data',
};
export const kindOf = (kind: string) => KINDS[kind] ?? kind;

const LOST: Record<string, string> = {
  too_long: 'The address is too long.',
  characters: 'No browser can ask for it.',
  reserved: 'The site keeps this name for itself.',
  in_use: 'Another page answers there.',
  external: 'It led to another site.',
};
export const lostBecause = (reason: string) => LOST[reason] ?? '';

const NOTES: Record<Note['kind'], string> = {
  shortcode: 'Shortcode',
  block: 'Block',
  element: 'HTML',
  style: 'Style',
  embed: 'Embedded content',
  content_type: 'Content type',
  field: 'Field',
  visibility: 'Not public',
  address: 'Address',
  media: 'File',
  comments: 'Comments',
  reference: 'Reference',
  file: 'In the export',
};
const VISIBILITY: Record<string, string> = { password: 'Behind a password', private: 'Private', scheduled: 'Scheduled', untitled: 'Without a title' };

/** The heading of a remark about the export. */
export function nameOf({ kind, name }: Pick<Note, 'kind' | 'name'>): string {
  if (kind === 'visibility') return VISIBILITY[name] ?? NOTES.visibility;
  // Remarks about the export itself, or the path of a file in it.
  if (kind === 'file' && name) return /[./]/.test(name) ? name : name[0]!.toUpperCase() + name.slice(1);
  return name ? `${NOTES[kind]}: ${name}` : NOTES[kind];
}

/** Where the editor shows an entry or a page. */
export function linkTo(kind: string | null, id: string | null): string {
  if (!kind || !id) return '';
  if (kind === 'item') return '?item=' + encodeURIComponent(id);
  return ['page', 'template', 'list', 'home', 'item_template'].includes(kind) ? '?page=' + encodeURIComponent(id) : '';
}

/** What an import came to, in a few lines. */
export function results(job: Pick<Job, 'progress'>): string[] {
  const of = (step: Step) => job.progress.find((p) => p.step === step);
  const lines: string[] = [];
  const say = (step: Step, one: string, many = one + 's', fresh = '') => {
    const p = of(step);
    if (!p?.total) return;
    if (p.reused === p.total) {
      lines.push(`${count(p.reused, one, many)}, here already`);
      return;
    }
    const extra = [
      p.published && `${p.published.toLocaleString()} online`,
      p.reused && `${p.reused.toLocaleString()} here already`,
      p.skipped && `${p.skipped.toLocaleString()} left out`,
      p.failed && `${p.failed.toLocaleString()} failed`,
    ].filter((part): part is string => !!part);
    lines.push(count(p.done, fresh + one, fresh + many) + (extra.length ? ` (${extra.join(', ')})` : ''));
  };
  say('collection', 'collection', 'collections', 'new ');
  say('item', 'entry', 'entries');
  say('page', 'page');
  say('file', 'file');
  say('redirect', 'old address leads to its new page', 'old addresses lead to their new pages');
  if (of('look')?.done) lines.push('The menu of the site, in its header');
  return lines;
}
