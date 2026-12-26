# @gessocms/client

Read and write the content of a [GessoCMS](https://gessocms.com) site from TypeScript or JavaScript. No dependencies, MIT.

```ts
import { createClient } from '@gessocms/client';
import type { Content } from './content.js'; // written by `gesso types`

const gesso = createClient<Content>({ url: 'https://www.example.com', key: process.env.GESSO_KEY });

const { data } = await gesso.items('posts', { sort: '-publishedAt', expand: ['author'] }); // online, needs no key
const draft = await gesso.manage.items('posts').create({ data: { title: 'Second' } });
await gesso.manage.items('posts').publish(draft.id);
```

A key belongs on a server, never into code that a browser loads.

[How keys, revisions and errors work](https://docs.gessocms.com/build/write-api/) · [A site with Astro](https://docs.gessocms.com/build/astro/)
