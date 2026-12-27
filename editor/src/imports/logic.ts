import type {
  Choices, CollectionChoice, FieldChoice, Job, JobRow, Note, Plan, PlannedCollection, PlannedField, Progress, Report, Step,
} from './api';
import { t } from '../words';
import { asSaid } from '../api/said';

export const count = (n: number, one: string, many: string) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

/** Every export has another name for its things, so these are the ones of this site. */
export const STEPS: Record<Step, string> = {
  collection: t('imports.logic.collections'),
  field: t('imports.logic.fields'),
  file: t('imports.logic.pictures_and_files'),
  aside: t('imports.logic.drafts_that_make_room'),
  item: t('imports.logic.entries'),
  link: t('imports.logic.references_between_entries'),
  page: t('imports.logic.pages'),
  template: t('imports.logic.layouts'),
  list: t('imports.logic.list_pages'),
  home: t('imports.logic.start_page'),
  redirect: t('imports.logic.old_addresses'),
  look: t('imports.logic.menu_colors_and_fonts'),
  front: t('imports.logic.home_page'),
  form: t('imports.logic.forms'),
};

export const ONE: Record<Step, string> = {
  collection: t('imports.logic.collection'),
  field: t('imports.logic.field'),
  file: t('imports.logic.file'),
  aside: t('imports.logic.draft_of_this_site'),
  item: t('imports.logic.entry'),
  link: t('imports.logic.reference'),
  page: t('imports.logic.page'),
  template: t('imports.logic.layout'),
  list: t('imports.logic.list_page'),
  home: t('imports.logic.start_page'),
  redirect: t('imports.logic.old_address'),
  look: t('imports.logic.menu_or_colors'),
  front: t('imports.logic.home_page'),
  form: t('imports.logic.form'),
};

export const isActive = (job: Pick<JobRow, 'state'>) => ['reading', 'running', 'undoing'].includes(job.state);

export function stateOf(job: Pick<JobRow, 'state' | 'is_undo'>): string {
  switch (job.state) {
    case 'reading': return t('imports.logic.reading_the_file');
    case 'review': return t('imports.logic.waits_for_you');
    case 'running': return t('imports.logic.importing');
    case 'undoing': return t('imports.logic.taking_it_back');
    case 'cancelled': return job.is_undo ? t('imports.logic.taken_back_in_part') : t('imports.logic.cancelled');
    case 'failed': return job.is_undo ? t('imports.logic.taken_back_in_part') : t('imports.logic.stopped');
    case 'done': return t('imports.logic.imported');
    case 'undone': return t('imports.logic.taken_back');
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
  return { part: all ? done / all : 0, step: next ? STEPS[next.step] : undoing || !toPublish ? t('imports.logic.finishing') : t('imports.logic.putting_it_online') };
}

/** "7 posts, 2 categories and 3 pages" */
export function found(plan: Plan): string {
  const parts = plan.collections
    .filter((c) => c.counts.total)
    // The names of an export are the plural, in any language. A file has any name.
    .map((c) => (c.counts.total === 1 || c.kind === 'other' ? t('imports.logic.in', { total: count(c.counts.total, t('imports.logic.entry_2'), t('imports.logic.entries_2')), value: c.kind === 'other' ? c.name : c.name.toLowerCase() })
      : `${c.counts.total.toLocaleString()} ${c.name.toLowerCase()}`));
  if (plan.pages.counts.total) parts.push(count(plan.pages.counts.total, t('imports.logic.page_2'), t('imports.logic.pages_2')));
  if (plan.files.total) parts.push(count(plan.files.total, t('imports.logic.file_2'), t('imports.logic.files_2')));
  return listOf(parts) || t('imports.logic.nothing');
}

export function listOf(parts: string[]): string {
  return parts.length < 2 ? (parts[0] ?? '') : t('imports.logic.and', { parts: parts.slice(0, -1).join(', '), parts2: parts[parts.length - 1] });
}

const FORMS = /contact[ -]form|wpcf7|wpforms|gravityform|ninja[-_]form|formidable|forminator|fluentform|caldera|mc4wp|^feedback$/i;

/** What stays at the old site, in plain words. The details are further down. */
export function staysBehind(plan: Plan, format: string | null): string[] {
  const out: string[] = [];
  const of = (kind: Note['kind']) => plan.notes.filter((note) => note.kind === kind);
  const names = (list: Note[]) => {
    const all = [...new Set(list.map((note) => note.name))];
    return listOf(all.length > 4 ? [...all.slice(0, 3), t('imports.logic.more', { value: all.length - 3 })] : all);
  };
  const codes = [...of('shortcode'), ...of('block').filter((note) => note.name !== 'Elementor')];
  const types = of('content_type').filter((note) => note.name !== 'trash');
  if (plan.comments.total) out.push(t('imports.logic.by_visitors_this_site_has', { total: count(plan.comments.total, t('imports.logic.comment'), t('imports.logic.comments')) }));
  if ([...codes, ...of('content_type')].some((note) => FORMS.test(note.name))) out.push(t('imports.logic.forms_and_what_people_sent'));
  else if (plan.forms.total) out.push(t('imports.logic.what_people_sent_through_forms'));
  if (types.some((note) => note.name.startsWith('shop_'))) out.push(t('imports.logic.orders_coupons_and_other_data'));
  const plugins = codes.filter((note) => !FORMS.test(note.name));
  if (plugins.length) out.push(t('imports.logic.what_plugins_showed_inside_the', { plugins: names(plugins) }));
  const fields = of('field').filter((note) => asSaid(note.detail).startsWith('Pages have no'));
  if (fields.length) out.push(t('imports.logic.custom_fields_of_pages_those', { fields: names(fields) }));
  for (const c of plan.collections) {
    const lost = c.target === 'skip' ? [] : c.fields.filter((f) => f.target === 'skip' && f.filled);
    if (lost.length) out.push(t('imports.logic.fields_of_that_go_nowhere', { name: c.name, lost: listOf(lost.map((f) => f.name)) }));
  }
  // What is here already shows its files.
  if (plan.files.unused && !plan.known) out.push(t('imports.logic.of_the_old_library_that', { unused: count(plan.files.unused, t('imports.logic.file_2'), t('imports.logic.files_2')) }));
  if (format === 'WordPress') out.push(t('imports.logic.the_theme_plugins_and_their'));
  if (format === 'Ghost') out.push(t('imports.logic.the_theme_and_its_settings'));
  return out;
}

/** "Posts at /posts/ and Events on your page /events/" */
export function listPages(plan: Plan): string {
  return listOf(plan.lists.filter((list) => list.place !== 'taken').map((list) => {
    const name = plan.collections.find((c) => c.source === list.collection)?.name ?? list.collection;
    const path = `/${list.path}${list.path && '/'}`;
    return typeof list.place === 'object' ? t('imports.logic.list_on_your_page', { name, path }) : t('imports.logic.list_at', { name, path });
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

/** Items and pages visitors get, as the report counts them, and how many of them are categories, tags and writers. */
export function goesOnline(plan: Plan): { all: number; groups: number } {
  const sum = (list: PlannedCollection[]) => list.reduce((n, c) => n + c.counts.public, 0);
  return { all: sum(plan.collections) + plan.pages.counts.public, groups: sum(plan.collections.filter((c) => c.kind === 'terms' || c.kind === 'authors')) };
}

export function toggled(list: string[], value: string, on: boolean): string[] {
  const rest = list.filter((other) => other !== value);
  return on ? [...rest, value] : rest;
}

const KINDS: Record<string, string> = {
  text: t('imports.logic.short_text'),
  longtext: t('imports.logic.long_text'),
  richtext: t('imports.logic.formatted_text'),
  number: t('imports.logic.number'),
  date: t('imports.logic.date'),
  datetime: t('imports.logic.date_and_time'),
  bool: t('imports.logic.yes_or_no'),
  select: t('imports.logic.choice'),
  image: t('imports.logic.picture'),
  gallery: t('imports.logic.pictures'),
  file: t('imports.logic.file'),
  url: t('imports.logic.link'),
  email: t('imports.logic.e_mail_address'),
  color: t('imports.logic.color'),
  ref: t('imports.logic.another_entry'),
  multiref: t('imports.logic.other_entries'),
  repeater: t('imports.logic.rows_of_fields'),
  json: t('imports.logic.data'),
};
export const kindOf = (kind: string) => KINDS[kind] ?? kind;

const LOST: Record<string, string> = {
  too_long: t('imports.logic.the_address_is_too_long'),
  characters: t('imports.logic.no_browser_can_ask_for'),
  reserved: t('imports.logic.the_site_keeps_this_name'),
  in_use: t('imports.logic.another_page_answers_there'),
  external: t('imports.logic.it_led_to_another_site'),
};
export const lostBecause = (reason: string) => LOST[reason] ?? '';

const NOTES: Record<Note['kind'], string> = {
  shortcode: t('imports.logic.shortcode'),
  block: t('imports.logic.block'),
  element: 'HTML',
  style: t('imports.logic.style'),
  embed: t('imports.logic.embedded_content'),
  content_type: t('imports.logic.content_type'),
  field: t('imports.logic.field'),
  visibility: t('imports.logic.not_public'),
  address: t('imports.logic.address'),
  media: t('imports.logic.file'),
  comments: t('imports.logic.comments'),
  reference: t('imports.logic.reference'),
  words: t('imports.logic.missing_text'),
  file: t('imports.logic.in_the_export'),
};
const VISIBILITY: Record<string, string> = { password: t('imports.logic.behind_a_password'), private: t('imports.logic.private'), scheduled: t('imports.logic.scheduled'), untitled: t('imports.logic.without_a_title') };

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
export function results(job: Pick<Job, 'progress' | 'next'>, report?: Pick<Report, 'menu' | 'look'>): string[] {
  const of = (step: Step) => job.progress.find((p) => p.step === step);
  const lines: string[] = [];
  const say = (step: Step, one: string, many: string, made = [one, many] as const) => {
    const p = of(step);
    if (!p?.total) return;
    if (p.reused === p.total) {
      lines.push(t('imports.logic.here_already', { reused: count(p.reused, one, many) }));
      return;
    }
    const extra = [
      p.published && t('imports.logic.online', { published: p.published.toLocaleString() }),
      p.reused && t('imports.logic.here_already_2', { reused: p.reused.toLocaleString() }),
      p.skipped && t('imports.logic.left_out', { skipped: p.skipped.toLocaleString() }),
      p.failed && t('imports.logic.failed', { failed: p.failed.toLocaleString() }),
      step === 'redirect' && !!job.next?.feeds_wait && t('imports.logic.for_feeds', { feeds: job.next.feeds_wait.toLocaleString() }),
    ].filter((part): part is string => !!part);
    lines.push(count(p.done, ...made) + (extra.length ? ` (${extra.join(', ')})` : ''));
  };
  say('collection', t('imports.logic.content_type_2'), t('imports.logic.content_types'), [t('imports.logic.new_content_type'), t('imports.logic.new_content_types')]);
  say('item', t('imports.logic.item'), t('imports.logic.items'));
  say('page', t('imports.logic.page_2'), t('imports.logic.pages_2'));
  say('file', t('imports.logic.file_2'), t('imports.logic.files_2'));
  say('redirect', t('imports.logic.old_address_leads_to_its'), t('imports.logic.old_addresses_lead_to_their'));
  say('form', t('imports.logic.form_2'), t('imports.logic.forms_2'));
  if (report?.look) lines.push(t('imports.logic.the_colors_and_fonts_of'));
  if (report?.menu) lines.push(t('imports.logic.the_menu_of_the_site'));
  return lines;
}
