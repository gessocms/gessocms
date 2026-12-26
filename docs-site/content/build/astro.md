+++
title = "A site with Astro"
description = "Build a small website with Astro that lists events from Gesso and lets visitors suggest one."
weight = 79
[extra]
group = "Programs"
+++

Gesso can publish your site by itself. It can also be the place where people write, while a website of your own shows it. This page builds such a website with [Astro](https://astro.build): it lists events, has a page for each, and takes suggestions from visitors as drafts. It has four pages of code, and takes about 20 minutes.

You need a running Gesso with an owner account, see [Install Gesso](@/run/install.md), and Node 22 or later. The commands ask Gesso at `http://127.0.0.1:4848`. For another address, set `GESSO_URL`.

## 1. Content type

Make a key under **Settings → Connections → API keys**, with the scopes `schema:read`, `schema:write`, `content:read`, `content:write` and `content:publish`. Call it “Setup”. You delete it at the end.

```sh
mkdir -p events/src && cd events
export GESSO_KEY=gso_…
```

`gesso.schema.json`:

<!-- file: gesso.schema.json -->
```json
{
  "version": 1,
  "collections": [
    {
      "slug": "events",
      "name": "Events",
      "singularName": "Event",
      "titleField": "title",
      "fields": [
        { "key": "title", "name": "Title", "type": "text", "required": true },
        { "key": "day", "name": "Day", "type": "date", "required": true },
        { "key": "place", "name": "Place", "type": "text" },
        { "key": "about", "name": "About", "type": "longtext" }
      ]
    }
  ]
}
```

```sh
gesso schema push
```

It shows what it will do and asks. After that, **Events** is in the menu of the editor. Write one there, or here:

```sh
echo '{ "title": "Harbour walk", "day": "2030-05-04", "place": "Pier 3" }' \
  | gesso content set events/harbour-walk - --publish
```

Then let Gesso write the types:

```sh
gesso types --out src/content.ts
```

## 2. The project

`package.json`:

```json
{
  "name": "events",
  "private": true,
  "type": "module",
  "scripts": {
    "dev": "astro dev",
    "build": "astro build",
    "start": "node dist/server/entry.mjs"
  }
}
```

<!-- not run: downloads from npm -->
```sh
npm install astro @astrojs/node ./gessocms-client-0.0.1.tgz
```

The last one is the [client](@/build/write-api.md#typescript), which you build from the repository until it is on npm.

`astro.config.mjs`:

```js
import node from '@astrojs/node';
import { defineConfig, envField } from 'astro/config';

export default defineConfig({
  adapter: node({ mode: 'standalone' }),
  env: {
    schema: {
      GESSO_URL: envField.string({ context: 'server', access: 'secret', default: 'http://127.0.0.1:4848' }),
      GESSO_KEY: envField.string({ context: 'server', access: 'secret' }),
    },
  },
});
```

Astro reads the key when the server runs. It refuses to build when code for the browser asks for it.

`src/gesso.ts`:

```ts
import { createClient } from '@gessocms/client';
import { GESSO_KEY, GESSO_URL } from 'astro:env/server';
import type { Content } from './content';

export const gesso = createClient<Content>({ url: GESSO_URL, key: GESSO_KEY });
```

## 3. Show events

`src/pages/index.astro`:

```astro
---
import { gesso } from '../gesso';

export const prerender = false;

const { data: events } = await gesso.items('events', { sort: 'day', limit: 50 });
---
<html lang="en">
  <head><meta charset="utf-8" /><meta name="viewport" content="width=device-width" /><title>Events</title></head>
  <body>
    <h1>Events</h1>
    <ul>
      {events.map(({ slug, data }) => (
        <li><a href={`/events/${slug}`}>{data.title}</a>, {data.day}{data.place && `, ${data.place}`}</li>
      ))}
    </ul>
    <p><a href="/suggest">Suggest an event</a></p>
  </body>
</html>
```

`src/pages/events/[slug].astro`:

```astro
---
import { gesso } from '../../gesso';

export const prerender = false;

const event = await gesso.item('events', Astro.params.slug!);
if (!event) return new Response('There is no such event.', { status: 404 });
const { title, day, place, about } = event.data;
---
<html lang="en">
  <head><meta charset="utf-8" /><meta name="viewport" content="width=device-width" /><title>{title}</title></head>
  <body>
    <h1>{title}</h1>
    <p>{day}{place && `, ${place}`}</p>
    {about && <p>{about}</p>}
    <p><a href="/">All events</a></p>
  </body>
</html>
```

These two read only what is online and send no key. A draft never appears here, whatever the key could read.

## 4. Take suggestions

A visitor suggests an event, and it becomes a draft that you read in the editor before anybody else sees it. The browser sends the form to your website, and your website has the key.

`src/pages/suggest.astro`:

```astro
---
import { GessoError } from '@gessocms/client';
import { gesso } from '../gesso';

export const prerender = false;

let sent = false;
let problem = '';
if (Astro.request.method === 'POST') {
  const form = await Astro.request.formData();
  const text = (name: string) => String(form.get(name) ?? '').trim().slice(0, 1000);
  try {
    await gesso.manage.items('events').create({
      data: { title: text('title'), day: text('day'), place: text('place'), about: text('about') },
    });
    sent = true;
  } catch (cause) {
    if (!(cause instanceof GessoError)) throw cause;
    console.error(cause.code, cause.message);
    problem = cause.code === 'validation' ? 'Please check the title and the day.' : 'This did not work. Please try again later.';
    Astro.response.status = cause.code === 'validation' ? 422 : 503;
  }
}
---
<html lang="en">
  <head><meta charset="utf-8" /><meta name="viewport" content="width=device-width" /><title>Suggest an event</title></head>
  <body>
    <h1>Suggest an event</h1>
    {sent ? <p>Thank you. We read it before it appears.</p> : (
      <form method="post">
        {problem && <p role="alert">{problem}</p>}
        <p><label>Title <input name="title" required maxlength="100" /></label></p>
        <p><label>Day <input name="day" type="date" required /></label></p>
        <p><label>Place <input name="place" maxlength="100" /></label></p>
        <p><label>About <textarea name="about" maxlength="1000"></textarea></label></p>
        <p><button>Send</button></p>
      </form>
    )}
    <p><a href="/">All events</a></p>
  </body>
</html>
```

For a real website, put a limit on how often one visitor can send this form. A key can write 300 times in a minute.

## 5. A key for the website

The website needs far less than you did. Make a second key, “Events website”: only for the content type **Events**, only with `content:read` and `content:write`. Then the worst that somebody could do with it is to read and write drafts of events.

`.env`:

```sh
GESSO_KEY=gso_…
```

Keep `.env` out of git. Now start it:

<!-- not run: needs the packages of the step above -->
```sh
npm run dev
```

Open `http://localhost:4321`, suggest an event, and look into **Events** in the editor: it is there as a draft. Publish it, and it is on the list. 
On a server, Astro takes a form only from a domain that it knows. Add yours to `astro.config.mjs`, above `adapter`:

```js
security: { allowedDomains: [{ hostname: 'events.example.com', protocol: 'https' }] },
```

Then run `npm run build`, and start it with the key in the environment: `GESSO_KEY=gso_… npm start`. The proxy in front of it has to send `X-Forwarded-Host` and `X-Forwarded-Proto`.

At the end, delete the key “Setup”.

## Files instead of a server

If nobody writes through your website, it can be plain files. Leave out `src/pages/suggest.astro` and `prerender = false`, and give the page of an event its list:

```ts
export async function getStaticPaths() {
  const events = await Array.fromAsync(gesso.allItems('events'));
  return events.map((event) => ({ params: { slug: event.slug } }));
}
```

Then the website has to be built again when something goes online. Add a [webhook](@/build/webhooks.md#ask-how-publishing-goes) for `item.published` and `item.unpublished`. Most hosts have a build hook that starts a build with a `POST`, and its address goes into the webhook.
