import type { Collection, Field } from './collections';

const field = (key: string, type: string, options: Field['options'] = {}): Field => ({ key, name: key, type, options });
export const posts: Collection = {
  id: 'c-posts', slug: 'posts', name: 'Posts', singular: 'Post', route: 'blog', templateId: 't', titleField: 'title',
  fields: [
    field('title', 'text'), field('cover', 'image'), field('body', 'richtext'), field('summary', 'text'), field('day', 'date'),
    field('author', 'ref', { collection: 'people' }), field('tags', 'multiref', { collection: 'tags' }), field('photos', 'gallery'),
    field('steps', 'repeater', { fields: [field('what', 'text'), field('photo', 'image')] }), field('hot', 'bool'), field('views', 'number'),
  ],
};
export const people: Collection = {
  id: 'c-people', slug: 'people', name: 'People', singular: 'Person', route: null, templateId: null, titleField: 'title',
  fields: [field('title', 'text'), field('photo', 'image'), field('site', 'url')],
};
export const tags: Collection = { ...people, id: 'c-tags', slug: 'tags', name: 'Tags', singular: 'Tag', fields: [field('title', 'text')] };
