#!/usr/bin/env python3
"""Measure how long people wait until a post is online, and how many files that changes.

  scripts/publish-speed.py target/release/gesso --posts 5000
  scripts/publish-speed.py NEW --posts 1000,5000 --budgets scripts/publish-budgets.json

A blog from the starter, filled through the importer. Then what an editor does on an
ordinary day: a new post, a correction of it, a correction of another of the newest,
an old post, a picture that gets another description in the library, and taking a post
offline. At last the menu, which is on every page, and a
correction while those pages are made again. "Online" is when a visitor gets the change on
the page itself, the front page, the list and the feed. "Done" is when no work is
left. Files are compared by what is in them, since a deploy sends those that differ.
Only the standard library, macOS or Linux, and nothing but 127.0.0.1.
"""
import argparse, hashlib, json, os, platform, statistics, sys, tempfile, threading, time

import footprint
from footprint import API, Client, Run, Watch, free_port

STEPS = ('new post', 'correct it', 'correct another of the newest', 'change an old post',
         'describe a picture', 'give it another address', 'take one with an old address offline', 'take it offline',
         'the next new post', 'change the menu of every page', 'correct a post meanwhile')


def contents(folder):
    """Every file of the published site and what is in it."""
    found = {}
    for place, _, names in os.walk(folder):
        for name in names:
            path = os.path.join(place, name)
            with open(path, 'rb') as file:
                found[os.path.relpath(path, folder)] = hashlib.blake2b(file.read()).digest()
    return found


def differing(before, after):
    """Files that are new or hold something else, and those that are gone. Without the
    compressed copies, which a deploy leaves out, and without what only Gesso reads."""
    def counts(rel):
        return not rel.endswith(('.br', '.gz')) and not os.path.basename(rel).startswith('.')
    sent = [rel for rel, body in after.items() if counts(rel) and before.get(rel) != body]
    gone = [rel for rel in before if counts(rel) and rel not in after]
    return sorted(sent), sorted(gone)


class Speed(Run):
    search = False

    def prepare(self):
        self.seed()
        self.settle()
        self.public = os.path.join(self.server.data, 'public')
        if self.search:
            # A search box, whose files have every word of every page.
            pages = self.owner.call('GET', f'{API}/pages')['pages']
            home = next(page['id'] for page in pages if page['slug'] == '')
            self.owner.call('POST', f'{API}/sites/{self.site}/pages/{home}/changes', {'keep': True, 'patch': [
                {'op': 'insert', 'parent': home, 'index': 0, 'node': {'id': '01J00000000000000000000VSE', 'kind': 'search'}}]})
            self.owner.call('POST', f'{API}/pages/{home}/publish')
            self.settle()

    def show_a_picture(self):
        """A post with a picture of the library."""
        picture = self.owner.upload(f'{API}/media', 'loaf.jpg', footprint.photo(400, 300))
        self.picture = picture.get('media', picture)['id']
        made = self.owner.call('POST', f'{API}/collections/{self.posts}/items', {
            'data': {'title': 'A loaf', 'summary': 'About bread.', 'body': '<p>Look.</p>', 'cover': self.picture}})
        made = made.get('item', made)
        self.owner.call('POST', f"{API}/items/{made['id']}/publish")
        self.settle()
        self.pictured = f"/blog/{made['slug']}/"

    def _online(self, places, began):
        """Seconds until each place says what it should, asked as visitors do."""
        visitor, found, waiting = Client(self.owner.port), {}, dict(places)
        while waiting:
            for path, is_there in list(waiting.items()):
                status, body = visitor.raw('GET', path, headers={'Accept-Encoding': 'identity'})
                if is_there(status, body.decode('utf-8', 'replace')):
                    found[path] = time.monotonic() - began
                    del waiting[path]
            if time.monotonic() - began > 90:
                sys.exit(f'not online after 90 seconds: {sorted(waiting)}')
            time.sleep(0.002)
        return found

    def step(self, name, work, places):
        """`work` is the click on Publish, or what stands for it."""
        before = contents(self.public)
        with Watch(self.server.pid) as watch:
            began = time.monotonic()
            answer = {}

            def click():
                work()
                answer['s'] = time.monotonic() - began
            clicking = threading.Thread(target=click)
            clicking.start()
            online = self._online(places, began)
            clicking.join()
            self.settle()
            done = time.monotonic() - began
        sent, gone = differing(before, contents(self.public))
        self.results.setdefault(name, []).append({
            'online_ms': max(online.values()) * 1000, 'answer_ms': answer['s'] * 1000, 'done_ms': done * 1000,
            'cpu_ms': watch.cpu * 1000, 'peak_mb': watch.peak / footprint.MB, 'files': len(sent), 'gone': len(gone)})
        self.last = sent
        return sent

    def day(self, turn):
        """Every step once, each right after the one before."""
        owner, title = self.owner, f'Fresh bread {turn}'
        says = lambda text: lambda status, body: status == 200 and text in body
        silent = lambda text: lambda status, body: status == 200 and text not in body
        lists = ('/', '/blog/', '/blog/feed.xml')

        def publish(id):
            return lambda: owner.call('POST', f'{API}/items/{id}/publish')

        def write(title):
            made = owner.call('POST', f'{API}/collections/{self.posts}/items', {
                'data': {'title': title, 'summary': 'About bread.', 'body': '<p>' + footprint.words(self.dice, 400) + '</p>'}})
            item = made.get('item', made)
            return item['id'], f"/blog/{item['slug']}/"

        def rename(id, title):
            owner.call('PATCH', f'{API}/items/{id}', {'set': {'title': title}})

        first, at = write(title)
        self.step('new post', publish(first), {path: says(title) for path in (at, *lists)})
        rename(first, f'Better bread {turn}')
        self.step('correct it', publish(first), {path: says(f'Better bread {turn}') for path in (at, *lists)})
        second = self.newest[turn % len(self.newest)]
        rename(second['id'], f'Corrected {turn}')
        self.step('correct another of the newest', publish(second['id']),
                  {path: says(f'Corrected {turn}') for path in (f"/blog/{second['slug']}/", '/blog/')})
        old = self.old[turn % len(self.old)]
        rename(old['id'], f'Old one {turn}')
        self.step('change an old post', publish(old['id']), {f"/blog/{old['slug']}/": says(f'Old one {turn}')})
        # The server publishes that by itself: the file is in use.
        self.step('describe a picture', lambda: owner.call('PATCH', f'{API}/media/{self.picture}', {'alt': f'Loaf number {turn}'}),
                  {self.pictured: says(f'alt="Loaf number {turn}"')})
        # Its first address leads to the second one, and to nothing once it is offline. One of the newest: without
        # an old post, all the pages of the list after it change.
        before, slug = f"/blog/{second['slug']}/", f'another-one-{turn}'
        owner.call('PATCH', f"{API}/items/{second['id']}", {'slug': slug, 'set': {}})
        self.step('give it another address', publish(second['id']),
                  {f'/blog/{slug}/': says(f'Corrected {turn}'), before: lambda status, _: status == 301})
        nothing = lambda status, _: status == 404
        self.step('take one with an old address offline', lambda: owner.call('POST', f"{API}/items/{second['id']}/unpublish"),
                  {f'/blog/{slug}/': nothing, before: nothing})
        publish(second['id'])()
        second['slug'] = slug
        self.settle()
        gone = {path: silent(f'Better bread {turn}') for path in lists}
        gone[at] = nothing
        self.step('take it offline', lambda: owner.call('POST', f'{API}/items/{first}/unpublish'), gone)
        next_, at = write(f'Next loaf {turn}')
        self.step('the next new post', publish(next_), {path: says(f'Next loaf {turn}') for path in (at, *lists)})

        def menu(name):
            look = owner.call('GET', f'{API}/sites/{self.site}/appearance')
            look['links'][0]['label'] = name
            owner.call('PUT', f'{API}/sites/{self.site}/appearance', look)
        self.step('change the menu of every page', lambda: menu(f'Bakery {turn}'),
                  {path: says(f'Bakery {turn}') for path in ('/', '/blog/')})
        rename(next_, f'Last loaf {turn}')
        menu(f'Breads {turn}')
        self.step('correct a post meanwhile', publish(next_), {path: says(f'Last loaf {turn}') for path in (at, *lists)})

    def measure(self, rounds):
        import random
        self.dice = random.Random(1)
        try:
            self.prepare()
            self.show_a_picture()
            ask = '/api/v1/collections/posts/items?limit=6&sort='
            self.newest = self.owner.call('GET', ask + '-publishedAt')['data'][2:]
            self.old = self.owner.call('GET', ask + 'publishedAt')['data'][1:]
            for turn in range(rounds):
                self.day(turn)
            return self.results
        finally:
            self.server.stop()


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('binary')
    args.add_argument('--posts', default='1000,5000')
    args.add_argument('--rounds', type=int, default=3)
    args.add_argument('--port', type=int, default=0)
    args.add_argument('--search', action='store_true', help='with a search box on the front page')
    args.add_argument('--budgets', help='a file with the most each number may be')
    args.add_argument('--out', help='write the numbers to this file')
    args.add_argument('--keep', help='leave the data in this folder')
    args = args.parse_args()
    footprint.FREE.append('--site-url=https://blog.example')
    print(f'{platform.system()} {platform.machine()}, {os.cpu_count()} cores, {time.strftime("%Y-%m-%d")}, '
          f'median of {args.rounds}\n')
    numbers = {}
    for posts in map(int, args.posts.split(',')):
        with tempfile.TemporaryDirectory(prefix='gesso-speed-') as folder:
            if args.keep:
                folder = os.path.join(os.path.abspath(args.keep), str(posts))
                os.makedirs(folder)
            run = Speed(os.path.abspath(args.binary), posts, free_port(args.port), 0, folder)
            run.search = args.search
            found = run.measure(args.rounds)
        print(f'### {posts} posts\n\n| | online | answer | all done | processor | peak | files sent | removed |\n|---|---|---|---|---|---|---|---|')
        for name in STEPS:
            middle = {key: statistics.median(row[key] for row in found[name]) for key in found[name][0]}
            numbers[f'{posts}: {name}'] = middle
            print(f"| {name} | {middle['online_ms']:.0f} ms | {middle['answer_ms']:.0f} ms | {middle['done_ms']:.0f} ms | "
                  f"{middle['cpu_ms']:.0f} ms | {middle['peak_mb']:.0f} MB | {middle['files']:.0f} | {middle['gone']:.0f} |")
        print()
    if args.out:
        with open(args.out, 'w') as file:
            json.dump(numbers, file, indent=1)
    over = []
    if args.budgets:
        with open(args.budgets) as file:
            budgets = json.load(file)
        over += [f'{name} has no budget' for name in numbers if name not in budgets]
        for name, limits in budgets.items():
            if name not in numbers:
                continue
            for key, most in limits.items():
                if numbers[name][key] > most:
                    over.append(f'{name}: {key} is {numbers[name][key]:.0f}, at most {most}')
        print('\n'.join(f'over the budget: {line}' for line in over) or 'All budgets kept.')
    sys.exit(1 if over else 0)


if __name__ == '__main__':
    main()
