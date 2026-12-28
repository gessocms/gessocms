// Only checked, never run: what a program with the types of a site can write.
import { createClient, type AnyContent, type Image } from '../src/index.ts';

interface Posts {
  title: string;
  price?: number;
  author?: string;
  photos?: string[];
}
interface People {
  title: string;
  photo?: string;
}
interface Content {
  posts: { data: Posts; links: { author: 'people'; photos: 'image' } };
  people: { data: People; links: { photo: 'image' } };
}

const gesso = createClient<Content>({ url: 'http://localhost', key: 'k' });

export async function checked() {
  const plain = await gesso.items('posts', { filter: { price: { gte: 10 }, title: 'a' }, sort: '-price' });
  const id: string | undefined = plain.data[0]!.data.author;
  const full = await gesso.item('posts', 'first', { expand: ['author.photo', 'photos'] });
  const name: string | undefined = full?.data.author?.data.title;
  const photos: Image[] | undefined = full?.data.photos;
  // @ts-expect-error there is no such collection
  await gesso.items('nothing');
  // @ts-expect-error there is no such field
  await gesso.items('posts', { filter: { colour: 'red' } });
  await gesso.items('posts', { filter: { 'author.title': 'Ida' }, anyOf: [{ price: { lt: 10 } }, { title: 'a' }] });
  // @ts-expect-error a price leads to no other item
  await gesso.items('posts', { filter: { 'price.title': 'a' } });
  // @ts-expect-error a price leads nowhere
  await gesso.items('posts', { expand: ['price'] });
  const made = await gesso.manage.items('posts').create({ data: { title: 'New', price: 3 } });
  await gesso.manage.items('posts').change(made.id, { data: { price: null } }, { revision: made.revision });
  // @ts-expect-error a price is a number
  await gesso.manage.items('posts').change(made.id, { data: { price: '3' } });
  // @ts-expect-error one thing at a time
  const wrong: Parameters<typeof gesso.manage.pages.change>[1] = { changes: 3 };

  const any = createClient<AnyContent>({ url: 'http://localhost' });
  const some = (await any.item('posts', 'first', { expand: ['author'] }))?.data.whatever;
  const other = (await createClient({ url: 'http://localhost' }).items('posts')).data[0]?.data.title;
  return [id, name, photos, wrong, some, other];
}
