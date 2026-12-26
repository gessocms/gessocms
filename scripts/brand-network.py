#!/usr/bin/env python3
"""One head office and many locations, each a program of its own, on this computer.

  scripts/brand-network.py target/release/gesso                    120 locations
  scripts/brand-network.py NEW --older OLD --locations 24          one of them runs OLD

Plays a year of a brand in a minute or two: one change for everybody, locations
that are switched off, that have a version of their own, that come later or leave,
a service with exceptions, and taking all of it back. After each step it looks at
the published files of every location. It says how long each step took and what all
programs together cost, at rest and while they fetch. Only the standard library,
and nothing but 127.0.0.1.
"""
import argparse, concurrent.futures, hashlib, json, os, random, shutil, subprocess, sys, tempfile, time
import footprint
from footprint import API, MB, Client, Server, free_port, usage

BRAND = '/sites/default/brand'


class Site(Server):
    """One website. `binary` may change between two starts, as with an update."""

    def __init__(self, binary, folder, name, port):
        super().__init__(binary, os.path.join(folder, name), port)
        self.name, self.client, self.site = name, None, None

    def start(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith('GESSO_')}
        with open(self.data + '.log', 'ab') as log:
            self.process = subprocess.Popen(
                [self.binary, '--addr', f'127.0.0.1:{self.port}', '--origin', f'http://localhost:{self.port}',
                 '--site-url', f'https://site-{self.port}.example', '--data-dir', self.data, '--brand-local', *footprint.FREE], stdout=log, stderr=log, env=env)
        until(lambda: self.answers(), f'{self.name} starts', every=0.02)

    def answers(self):
        if self.process.poll() is not None:
            sys.exit(f'{self.name} did not start, see {self.data}.log')
        try:
            return Client(self.port).raw('GET', '/healthz')[0] == 200
        except OSError:
            return False

    def owner(self):
        """Signed in, with an account if there is none."""
        if not self.client:
            self.client = Client(self.port).sign_in(first=True)
            if not self.get('/sites')['sites']:
                self.ask('POST', '/pages', {'title': 'Home', 'slug': ''})
            self.site = self.get('/sites')['sites'][0]['id']
        return self.client

    def ask(self, method, path, body=None):
        path = path.replace('/sites/default', f'/sites/{self.site}') if self.site else path
        return self.client.call(method, API + path, body)

    def get(self, path):
        return self.ask('GET', path)

    def edit(self, page, *patch):
        self.ask('POST', f'/sites/default/pages/{page}/changes', {'patch': patch, 'keep': True})

    def tree(self, page):
        return self.get(f'/pages/{page}')['root']

    def fill(self, page, *blocks):
        root = self.tree(page)['id']
        self.edit(page, *({'op': 'insert', 'parent': root, 'index': at, 'node': one} for at, one in enumerate(blocks)))

    def shown(self, path):
        """What visitors get, or nothing."""
        try:
            with open(os.path.join(self.data, 'public', path, 'index.html')) as f:
                return f.read()
        except FileNotFoundError:
            return ''

    def files(self):
        found = {}
        root = os.path.join(self.data, 'public') + os.sep
        for folder, _, names in os.walk(os.path.realpath(root)):
            for name in names:
                path = os.path.join(folder, name)
                with open(path, 'rb') as f:
                    found[os.path.relpath(path, os.path.realpath(root))] = hashlib.sha256(f.read()).hexdigest()
        return found


def until(done, what, seconds=180, every=0.05):
    began = time.monotonic()
    while not done():
        if time.monotonic() - began > seconds:
            sys.exit(f'did not happen: {what}')
        time.sleep(every)
    return time.monotonic() - began


def new_id():
    signs = '0123456789ABCDEFGHJKMNPQRSTVWXYZ'
    return '01' + ''.join(random.choices(signs, k=24))


def block(kind, children=(), **props):
    return {'id': new_id(), 'kind': kind, 'props': props, 'children': list(children)}


def items_of(collection):
    title = {**block('heading', text='Title', level=3), 'binding': {'collection': collection, 'field': 'title'}}
    return {**block('collection-list', [title]), 'binding': {'collection': collection, 'list': {'limit': 50}}}


class Cost:
    """What all programs together use during one step."""

    def __init__(self, sites):
        self.pids = [one.pid for one in sites if one.process and one.process.poll() is None]

    def __enter__(self):
        self.first = {pid: usage(pid) for pid in self.pids}
        self.began, self.peak = time.monotonic(), 0
        return self

    def look(self):
        self.peak = max(self.peak, sum(usage(pid).memory for pid in self.pids))
        return True

    def __exit__(self, *_):
        last = {pid: usage(pid) for pid in self.pids}
        self.seconds = time.monotonic() - self.began
        self.memory = sum(one.memory for one in last.values())
        self.peak = max(self.peak, self.memory)
        self.cpu = sum(last[pid].cpu - self.first[pid].cpu for pid in self.pids)
        self.wakeups = sum(last[pid].wakeups - self.first[pid].wakeups for pid in self.pids)

    def __str__(self):
        n = len(self.pids)
        return (f'{self.seconds:.1f} s, {self.cpu:.2f} s of one core ({100 * self.cpu / self.seconds:.2f} %), '
                f'{self.memory / MB:.0f} MB in {n} programs ({self.memory / MB / n:.1f} each), at most {self.peak / MB:.0f} MB, '
                f'{self.wakeups / self.seconds / n:.2f} wakeups a second each')


class Brand:
    def __init__(self, options, folder):
        self.options, self.folder, self.locations = options, folder, []
        self.head = Site(options.binary, folder, 'head', free_port(options.port))
        self.next_port = options.port_from
        self.calls = 0
        self.pool = concurrent.futures.ThreadPoolExecutor(options.parallel)

    def say(self, what, more=''):
        print(f'{what:<62} {more}', flush=True)

    def all(self):
        return [self.head, *self.locations]

    def running(self):
        return [one for one in self.locations if one.process and one.process.poll() is None]

    def put(self, path, body):
        return self.head.ask('PUT', BRAND + path, body)

    def post(self, path, body):
        return self.head.ask('POST', BRAND + path, body)

    def add(self, names):
        """Locations with an invitation, a folder and a running program each."""
        body = [{'name': name, 'groups': ['Texas'] if at % 3 == 0 else [], 'values': {'city': name, 'phone': f'555 {at:04}'}}
                for at, name in enumerate(names, len(self.locations))]
        invited = self.put('/locations', {'locations': body})['invitations']
        new = []
        for one in invited:
            while True:
                port, self.next_port = self.next_port, self.next_port + 1
                try:
                    site = Site(self.options.binary, self.folder, one['name'], free_port(port))
                    break
                except SystemExit:
                    continue
            site.id, site.invitation = one['id'], one['invitation']
            new.append(site)
        if self.options.older and not self.locations:
            new[1].binary = self.options.older

        def begin(site):
            env = {k: v for k, v in os.environ.items() if not k.startswith('GESSO_')}
            with open(site.data + '.log', 'ab') as log:
                subprocess.run([site.binary, '--data-dir', site.data, '--brand-local', 'join', site.invitation, '--name', site.name],
                               check=True, stdout=log, stderr=log, env=env)
            site.start()
        list(self.pool.map(begin, new))
        self.locations += new
        return new

    def send(self, things, **more):
        return self.post('/changes', {'things': things, **more})['id']

    def everywhere(self, holds, of=None, what='it is live'):
        """Seconds until visitors of all of them see it."""
        left = list(self.running() if of is None else of)

        def done():
            left[:] = [one for one in left if not holds(one)]
            return not left
        return until(done, what, every=0.02)

    def standing(self):
        found = {}
        for one in self.head.get(BRAND + '/locations')['locations']:
            state = one['standing'] if one['state'] == 'joined' else one['state']
            found[state] = found.get(state, 0) + 1
        return found

    def run(self):
        head, n = self.head, self.options.locations
        head.start()
        head.owner()
        for step in ('install', 'enable'):
            head.ask('POST', f'/sites/default/extensions/brand/{step}', {})
        self.put('/office', {'name': 'Glow', 'ownUpdates': True, 'keys': ['city', 'phone']})

        # A small website: ten pages, a list of services with a page each, a place, one free page.
        kind = head.ask('POST', '/sites/default/collections', {'name': 'Services', 'slug': 'services', 'route': 'services'})['id']
        services = [head.ask('POST', f'/collections/{kind}/items', {'slug': name, 'data': {'title': name}})['id']
                    for name in ('laser', 'facial', 'massage', 'peeling')]
        place = head.ask('POST', '/sites/default/parts', {'name': 'From this location'})['id']

        def page(slug, *blocks):
            made = head.ask('POST', '/pages', {'title': slug, 'slug': slug})['id']
            head.fill(made, *blocks)
            return made
        visit = page('visit', block('text', text='Visit us in {city}, call {phone}. Open until five.'))
        offers = page('offers', items_of('services'), {**block('part'), 'props': {'part': place}})
        free = page('hello', block('text', text='Hello from {city}.'))
        others = [page(f'page-{at}', *(block('text', text=f'{footprint.WORDS[i % 24]} ' * 40) for i in range(8))) for at in range(7)]
        for thing, sharing, rules in [(kind, 'fixed', {}), (place, 'own', {}), (free, 'free', {}), *((one, 'fixed', {}) for one in (visit, offers, *others))]:
            what = {kind: 'type', place: 'part'}.get(thing, 'page')
            self.put(f'/shared/{thing}', {'kind': what, 'sharing': sharing, 'rules': rules})
        self.send([kind, visit, offers, free, *others], title='The beginning')

        began = time.monotonic()
        self.add([f'City {at}' for at in range(n)])
        self.say(f'{n} new websites: made, connected and started', f'{time.monotonic() - began:.1f} s')
        older = self.locations[1] if self.options.older else None
        good = [one for one in self.locations if one is not older]
        self.everywhere(lambda one: f'Visit us in {one.name},' in one.shown('visit') and one.shown('page-6'), good)
        self.say('all of them show the pages of head office', f'{time.monotonic() - began:.1f} s from the start')
        until(lambda: self.standing().get('live') == len(good), 'head office knows')
        if older:
            said = next(one for one in self.head.get(BRAND + '/locations')['locations'] if one['id'] == older.id)
            assert 'newer version' in (said['trouble'] or ''), said
            self.say('one with an older Gesso stays as it is, and says', said['trouble'])

        time.sleep(self.options.settle)
        with Cost(self.all()) as cost:
            time.sleep(self.options.rest)
        self.say('at rest', cost)

        # One change, one click.
        def change(words):
            first = head.tree(visit)['children'][0]['id']
            head.edit(visit, {'op': 'set', 'id': first, 'prop': 'text', 'value': 'Visit us in {city}, call {phone}. ' + words})
        before = good[0].files()
        change('Closed on Monday.')
        with Cost(self.all()) as cost:
            at = time.monotonic()
            monday = self.send([visit], title='Monday')
            self.everywhere(lambda one: cost.look() and 'Closed on Monday' in one.shown('visit'), good)
            self.say(f'one change, live for the visitors of {len(good)} websites', f'{time.monotonic() - at:.2f} s')
            until(lambda: self.standing().get('live') == len(good), 'head office knows')
        self.say('during that change', cost)
        after = good[0].files()
        touched = sorted(name for name in {*before, *after} if before.get(name) != after.get(name))
        self.say('files that changed at a location', ', '.join(touched))
        assert not [name for name in touched if name.startswith(('page-', 'offers', 'services'))], touched

        # Switched off for a while.
        away = good[3:6]
        for one in away:
            one.stop()
        change('Closed on Tuesday.')
        at = time.monotonic()
        tuesday = self.send([visit], title='Tuesday')
        here = [one for one in good if one not in away]
        self.everywhere(lambda one: 'Closed on Tuesday' in one.shown('visit'), here)
        self.say(f'three are switched off: the other {len(here)}', f'{time.monotonic() - at:.2f} s')
        until(lambda: self.standing().get('silent') == 3, 'head office says who is away')
        one = next(one for one in head.get(BRAND + '/changes')['changes'] if one['id'] == tuesday)
        self.say('head office says', f'{one["live"]} of {one["count"]} live, not reachable: ' + ', '.join(sorted(o['name'] for o in one['open'] if o['why'] == 'silent')))
        for one in away:
            one.start()
        took = self.everywhere(lambda one: 'Closed on Tuesday' in one.shown('visit'), away)
        self.say('they are started again and have it', f'{took:.2f} s')

        if older:
            older.stop()
            older.binary = self.options.binary
            older.start()
            took = self.everywhere(lambda one: 'Closed on Tuesday' in one.shown('visit'), [older])
            self.say('the older one is updated and has everything', f'{took:.2f} s')
            good.append(older)

        # Its own version, and its own sections.
        own = good[7]
        own.owner()
        own.edit(free, {'op': 'insert', 'parent': own.tree(free)['id'], 'index': 0, 'node': block('text', text='Mine')})
        own.ask('POST', f'/pages/{free}/publish')
        own.fill(place, *(block('text', text=f'Section {at} of its own') for at in range(3)))
        own.ask('POST', f'/pages/{place}/publish')
        until(lambda: 'Mine' in own.shown('hello') and 'Section 2 of its own' in own.shown('offers'), 'its own things are live')
        refused = own.client.raw('POST', f'{API}/sites/{own.site}/pages/{visit}/changes', json.dumps({'keep': True, 'patch': [
            {'op': 'insert', 'parent': own.tree(visit)['id'], 'index': 0, 'node': block('text', text='Mine')}]}).encode(), {'Content-Type': 'application/json', 'Accept-Encoding': 'identity'})
        assert refused[0] == 409, refused
        until(lambda: next(o for o in head.get(BRAND + '/locations')['locations'] if o['id'] == own.id)['own'], 'head office knows of its own version')
        hello = head.tree(free)['children'][0]['id']
        head.edit(free, {'op': 'set', 'id': hello, 'prop': 'text', 'value': 'Good day from {city}.'})
        seen = self.post('/changes/check', {'things': [free]})
        named = [one['name'] for one in seen['locations'] if one['own']]
        assert named == [own.name], named
        self.send([free])
        self.everywhere(lambda one: 'Good day from' in one.shown('hello'), [one for one in good if one is not own])
        until(lambda: self.standing().get('live') == n, 'all are done')
        assert 'Mine' in own.shown('hello') and 'Good day' not in own.shown('hello')
        for at in range(5):
            head.edit(offers, {'op': 'insert', 'parent': head.tree(offers)['id'], 'index': at % 2, 'node': block('text', text=f'Note {at}')})
            self.send([offers])
            self.everywhere(lambda one: f'Note {at}' in one.shown('offers'), good)
            assert 'Section 2 of its own' in own.shown('offers')
        self.say('one has its own version and three own sections', 'kept through 6 changes of head office')

        # A service that three do not have, one that comes later, one that opts out.
        without = good[10:13]
        at = time.monotonic()
        self.put('/services', {'entries': [services[0]], 'audience': {'only': False, 'locations': [one.id for one in without]}})
        self.everywhere(lambda one: 'laser' not in one.shown('offers'), without)
        self.say('a service switched off at three', f'{time.monotonic() - at:.2f} s')
        late, = self.add(['Later'])
        self.everywhere(lambda one: 'laser' in one.shown('offers') and 'laser' in one.shown('services/laser'), [late])
        self.put('/services', {'entries': [services[0]], 'locations': [good[20 % len(good)].id], 'on': False})
        self.everywhere(lambda one: 'laser' not in one.shown('offers'), [good[20 % len(good)]])
        gone = {one.name for one in (*without, good[20 % len(good)])}
        until(lambda: self.standing().get('live') == n + 1, 'all are done')
        for one in self.locations:
            html = one.shown('offers')
            assert ('laser' in html) == (one.name not in gone), one.name
            assert 'massage' in html, one.name
            page_ = one.shown('services/laser')
            assert ('http-equiv="refresh"' in page_ or not page_) == (one.name in gone), one.name
            with open(os.path.join(one.data, 'public', 'sitemap.xml')) as f:
                assert ('services/laser' in f.read()) == (one.name not in gone), one.name
        self.say('one that came later has it, one more opted out', 'right in lists, pages and sitemaps of all')

        # One leaves, and keeps everything.
        left = good[15]
        left.owner()
        left.ask('DELETE', BRAND + '/home')
        had = left.shown('visit')
        change('Closed on Wednesday.')
        wednesday = self.send([visit], title='Wednesday')
        stay = [one for one in self.locations if one is not left]
        self.everywhere(lambda one: 'Closed on Wednesday' in one.shown('visit'), stay)
        time.sleep(1)
        assert left.shown('visit') == had and 'Tuesday' in had
        left.edit(visit, {'op': 'insert', 'parent': left.tree(visit)['id'], 'index': 0, 'node': block('text', text='On our own')})
        left.ask('POST', f'/pages/{visit}/publish')
        until(lambda: 'On our own' in left.shown('visit'), 'it can change everything')
        self.say('one left', 'its pages stay, are its own now, and get no changes')

        # All the way back.
        for change_, words in ((wednesday, 'Tuesday'), (tuesday, 'Monday'), (monday, 'Open until five')):
            at = time.monotonic()
            goes = self.head.get(BRAND + f'/changes/{change_}/back')['goes']
            self.post(f'/changes/{change_}/back', {'goes': len(goes)})
            self.everywhere(lambda one: words in one.shown('visit'), stay)
            self.say(f'taken back everywhere, "{words}" is back', f'{time.monotonic() - at:.2f} s')
        until(lambda: self.standing().get('live') == n, 'all are done')
        time.sleep(self.options.settle)
        with Cost(self.all()) as cost:
            time.sleep(self.options.rest)
        self.say('at rest again', cost)
        self.say('head office alone', f'{usage(head.pid).memory / MB:.0f} MB')
        self.say('it stands at', self.standing())


def main():
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument('binary')
    ask.add_argument('--older', help='a gesso that the second location runs at first')
    ask.add_argument('--locations', type=int, default=120)
    ask.add_argument('--port', type=int, default=5031, help='of head office')
    ask.add_argument('--port-from', type=int, default=15100, help='of the first location')
    ask.add_argument('--parallel', type=int, default=4, help='how many are started at once')
    ask.add_argument('--rest', type=float, default=60, help='seconds to measure at rest')
    ask.add_argument('--settle', type=float, default=10, help='seconds before that')
    ask.add_argument('--folder', help='where the websites are, removed afterwards')
    options = ask.parse_args()
    options.binary = os.path.realpath(options.binary)
    options.older = options.older and os.path.realpath(options.older)
    if options.locations < 21:
        ask.error('it takes 21 locations or more')
    folder = tempfile.mkdtemp(prefix='gesso-brand-', dir=options.folder)
    brand = Brand(options, folder)
    ended = False
    try:
        brand.run()
        ended = True
    finally:
        list(brand.pool.map(Site.stop, brand.all()))
        if ended:
            shutil.rmtree(folder)
        else:
            print(f'the folders and logs are in {folder}', file=sys.stderr)


if __name__ == '__main__':
    main()
