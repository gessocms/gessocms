import { host } from './host';
import { t } from '../../words';

export interface Choice {
  value: string;
  label?: string;
}
export interface Field {
  key: string;
  name: string;
  type: string;
  options: {
    /** Where a reference points. */
    collection?: string;
    /** Fields of each row of a repeater. */
    fields?: Field[];
    /** Choices of a select. */
    options?: Choice[];
  };
}
export interface Collection {
  id: string;
  slug: string;
  name: string;
  /** What one item is called. */
  singular: string;
  /** Its items have pages of their own below this address. */
  route: string | null;
  templateId: string | null;
  titleField: string | null;
  fields: Field[];
}

const text = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);

function fieldsFrom(raw: unknown): Field[] {
  const { isRecord } = host();
  return (Array.isArray(raw) ? raw : []).flatMap((f) => {
    if (!isRecord(f) || typeof f.key !== 'string' || typeof f.name !== 'string' || typeof f.type !== 'string') return [];
    const options = isRecord(f.options) ? f.options : {};
    const { collection, options: choices, fields } = options;
    return [{
      key: f.key,
      name: f.name,
      type: f.type,
      options: {
        ...(typeof collection === 'string' && { collection }),
        ...(Array.isArray(choices) && { options: choices as Choice[] }),
        ...(Array.isArray(fields) && { fields: fieldsFrom(fields) }),
      },
    }];
  });
}

export function collectionsFrom(data: unknown): Collection[] {
  const { isRecord } = host();
  const rows = isRecord(data) && Array.isArray(data.collections) ? data.collections : [];
  return rows.flatMap((c) =>
    isRecord(c) && typeof c.id === 'string' && typeof c.slug === 'string' && typeof c.name === 'string' && Array.isArray(c.fields)
      ? [{
          id: c.id,
          slug: c.slug,
          name: c.name,
          singular: text(c.singular_name) ?? t('panels.design.collections.item'),
          route: text(c.route),
          templateId: text(c.template_page_id),
          titleField: text(c.title_field),
          fields: fieldsFrom(c.fields),
        }]
      : [],
  );
}

let known: { siteId: string; all: Collection[] } | null = null;

/** The last collections read, so moving between blocks does not flash an empty picker. */
export function knownCollections(siteId: string | undefined): Collection[] | null {
  return known && known.siteId === siteId ? known.all : null;
}

export async function loadCollections(siteId: string, get: typeof fetch = fetch): Promise<Collection[]> {
  const res = await get(`/api/editor/sites/${encodeURIComponent(siteId)}/collections`);
  if (!res.ok) throw new Error(t('panels.design.collections.the_server_answered', { status: res.status }));
  const all = collectionsFrom(await res.json());
  known = { siteId, all };
  return all;
}
