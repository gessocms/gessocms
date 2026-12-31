#!/usr/bin/env python3
"""Measure what a running gesso costs: processor time, memory, wakeups, start and size.

  scripts/footprint.py target/release/gesso
  scripts/footprint.py NEW --versus OLD --rounds 3         in turns, on the same data
  scripts/footprint.py NEW --budgets scripts/footprint-budgets.json

Each size is a site of its own: a starter, then as many posts as asked for and a
tenth as many pages, brought in through the importer. Everything else is what
people do. Processor time and memory belong to the server process alone, so other
work on the machine disturbs them less than it would a clock. Only the standard
library, macOS or Linux, and nothing but 127.0.0.1.
"""
import argparse, ctypes, http.client, json, math, os, platform, random, shutil, signal, socket, statistics
import struct, subprocess, sys, tempfile, threading, time, zlib

MB = 1024 * 1024
API = '/api/editor'
PASSWORD = 'correct horse battery staple 1'
# The script is one address, and the limits for one address are not what it measures.
FREE = [f'--{kind}rate-limit-{what}=1000000' for kind in ('', 'site-', 'public-') for what in ('burst', 'refill')]


# --- What the system knows about a process ---------------------------------

class Usage:
    """Processor seconds, bytes of its own memory, and how often it was woken."""

    def __init__(self, cpu, memory, wakeups, instructions=0, tasks=None):
        self.cpu, self.memory, self.wakeups, self.instructions = cpu, memory, wakeups, instructions
        self.tasks = tasks

    def since(self, first):
        """Processor seconds and wakeups between two looks."""
        if self.tasks is None or first.tasks is None:
            return self.cpu - first.cpu, self.wakeups - first.wakeups
        # Linux forgets a thread that ended, so what is left is compared one by one.
        # The time of all, in steps of 10 ms, knows the ended ones too.
        more = [(ns - (was := first.tasks.get(task, (0, 0)))[0], woken - was[1])
                for task, (ns, woken) in self.tasks.items()]
        return max(sum(ns for ns, _ in more) / 1e9, self.cpu - first.cpu), sum(woken for _, woken in more)


NOTHING = Usage(0, 0, 0, tasks={})

if sys.platform == 'darwin':
    _lib = ctypes.CDLL('/usr/lib/libSystem.dylib')
    _base = (ctypes.c_uint32 * 2)()
    _lib.mach_timebase_info(_base)

    def usage(pid):
        # rusage_info_v4: 16 bytes, then 35 numbers of 8 bytes.
        raw = (ctypes.c_uint64 * 64)()
        if _lib.proc_pid_rusage(pid, 4, raw) != 0:
            raise ProcessLookupError(pid)
        n = raw[2:]
        ns = (n[0] + n[1]) * _base[0] / _base[1]
        # `phys_footprint` is the number of the activity monitor.
        return Usage(ns / 1e9, n[7], n[2] + n[3], n[29])
else:
    def usage(pid):
        tasks = {}
        for task in os.listdir(f'/proc/{pid}/task'):
            try:
                with open(f'/proc/{pid}/task/{task}/schedstat') as f:
                    ns = int(f.read().split()[0])
                with open(f'/proc/{pid}/task/{task}/status') as f:
                    tasks[task] = ns, int(f.read().split('voluntary_ctxt_switches:')[1].split()[0])
            except (FileNotFoundError, ProcessLookupError):
                pass  # a thread that ended meanwhile
        with open(f'/proc/{pid}/stat') as f:
            ticks = f.read().rsplit(')', 1)[1].split()
        cpu = (int(ticks[11]) + int(ticks[12])) / os.sysconf('SC_CLK_TCK')
        with open(f'/proc/{pid}/status') as f:
            memory = int(f.read().split('RssAnon:')[1].split()[0]) * 1024
        return Usage(cpu, memory, sum(woken for _, woken in tasks.values()), tasks=tasks)


class Watch:
    """What one step costs: `with Watch(pid) as w: ...`, then `w.cpu` and so on."""

    def __init__(self, pid, from_start=False):
        self.pid, self.from_start = pid, from_start

    def __enter__(self):
        self.done = threading.Event()
        self.first = NOTHING if self.from_start else usage(self.pid)
        self.peak = self.first.memory
        self.began = time.monotonic()
        self.look = threading.Thread(target=self._look, daemon=True)
        self.look.start()
        return self

    def _look(self):
        while not self.done.wait(0.005):
            try:
                self.peak = max(self.peak, usage(self.pid).memory)
            except (OSError, IndexError):
                return

    def __exit__(self, *_):
        last = usage(self.pid)
        self.done.set()
        self.look.join()
        self.seconds = time.monotonic() - self.began
        self.cpu, self.wakeups = last.since(self.first)
        self.instructions = last.instructions - self.first.instructions
        self.memory = last.memory
        self.peak = max(self.peak, last.memory)


# --- Server and client ------------------------------------------------------

def free_port(wanted):
    """One nobody listens on, or whatever is there would be measured instead."""
    with socket.socket() as probe:
        probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            probe.bind(('127.0.0.1', wanted))
        except OSError as error:
            sys.exit(f'port {wanted}: {error.strerror}')
        return probe.getsockname()[1]


class Server:
    def __init__(self, binary, data, port):
        self.binary, self.data, self.port, self.process = binary, data, port, None

    def start(self, watch=False):
        """Until the first answer. Returns seconds and processor seconds. `watch` goes
        on looking after that, for a `from_start`."""
        env = {k: v for k, v in os.environ.items() if not k.startswith('GESSO_')}
        began = time.monotonic()
        with open(self.data + '.log', 'ab') as log:
            self.process = subprocess.Popen(
                [self.binary, '--addr', f'127.0.0.1:{self.port}', '--data-dir', self.data, *FREE],
                stdout=log, stderr=log, env=env)
        # Much can happen before the first answer, such as building the site.
        self.birth = Watch(self.pid, from_start=True).__enter__()
        while time.monotonic() - began < 60:
            if self.process.poll() is not None:
                sys.exit(f'{self.binary} did not start, see {self.data}.log')
            try:
                if Client(self.port).raw('GET', '/healthz')[0] == 200:
                    took = time.monotonic() - began, usage(self.pid).since(NOTHING)[0]
                    if not watch:
                        self.birth.done.set()
                    return took
            except OSError:
                time.sleep(0.002)
        sys.exit(f'{self.binary} does not answer')

    @property
    def pid(self):
        return self.process.pid

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
            try:
                self.process.wait(20)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


class Client:
    def __init__(self, port):
        self.port, self.cookies, self.conn = port, {}, None

    def raw(self, method, path, body=None, headers=()):
        head = {'Host': f'localhost:{self.port}', 'Accept-Encoding': 'gzip', **dict(headers)}
        if self.cookies:
            head['Cookie'] = '; '.join(f'{k}={v}' for k, v in self.cookies.items())
            head['x-csrf-token'] = self.cookies.get('gesso_csrf', '')
        for again in (True, False):
            self.conn = self.conn or http.client.HTTPConnection('127.0.0.1', self.port, timeout=300)
            try:
                self.conn.request(method, path, body=body, headers=head)
                reply = self.conn.getresponse()
                data = reply.read()
                break
            except (http.client.RemoteDisconnected, ConnectionResetError, BrokenPipeError):
                self.conn = None  # it was idle for too long
                if not again:
                    raise
        for name, value in reply.getheaders():
            if name.lower() == 'set-cookie':
                key, value = value.split(';')[0].split('=', 1)
                self.cookies[key] = value
        if reply.will_close:
            self.conn = None
        return reply.status, data

    def call(self, method, path, body=None):
        body = None if body is None else json.dumps(body).encode()
        status, data = self.raw(method, path, body, {'Content-Type': 'application/json', 'Accept-Encoding': 'identity'})
        if not 200 <= status < 300:
            sys.exit(f'{method} {path}: {status} {data[:300]!r}')
        return json.loads(data) if data else None

    def upload(self, path, name, data):
        edge = 'gesso-footprint'
        head = (f'--{edge}\r\nContent-Disposition: form-data; name="file"; filename="{name}"\r\n'
                'Content-Type: application/octet-stream\r\n\r\n').encode()
        status, reply = self.raw('POST', path, head + data + f'\r\n--{edge}--\r\n'.encode(),
                                 {'Content-Type': f'multipart/form-data; boundary={edge}', 'Accept-Encoding': 'identity'})
        if not 200 <= status < 300:
            sys.exit(f'upload {name}: {status} {reply[:300]!r}')
        return json.loads(reply)

    def sign_in(self, first=False):
        self.raw('GET', '/editor/')
        who = {'email': 'owner@example.com', 'password': PASSWORD}
        if first:
            self.call('POST', '/api/auth/setup', {'name': 'Owner', **who})
        else:
            self.call('POST', '/api/auth/password/login', who)
        return self


# --- Content ------------------------------------------------------------------

WORDS = ('the stone garden opens in spring and closes when the first snow falls over old '
         'roofs while people walk slowly along the river with bread coffee and quiet music').split()


def words(dice, n):
    return ' '.join(dice.choices(WORDS, k=n))


def export(posts, pages, start=0):
    """A WordPress export with texts of about 3 KB."""
    dice = random.Random(posts + start)
    out = ['<?xml version="1.0" encoding="UTF-8"?><rss version="2.0" '
           'xmlns:content="http://purl.org/rss/1.0/modules/content/" xmlns:dc="http://purl.org/dc/elements/1.1/" '
           'xmlns:excerpt="http://wordpress.org/export/1.2/excerpt/" xmlns:wp="http://wordpress.org/export/1.2/">'
           '<channel><title>Old</title><link>http://old.test</link><wp:wxr_version>1.2</wp:wxr_version>'
           '<wp:base_site_url>http://old.test</wp:base_site_url><wp:base_blog_url>http://old.test</wp:base_blog_url>']
    kinds = ['post'] * posts + ['page'] * pages
    for i, kind in enumerate(kinds, start + 1):
        body = ''.join(f'<h2>{words(dice, 4)}</h2><p>{words(dice, 60)} <strong>{words(dice, 3)}</strong> '
                       f'<a href="http://old.test/{kind}-{start + 1}/">{words(dice, 3)}</a></p>' for _ in range(7))
        out.append(
            f'<item><title>{words(dice, 5).capitalize()} {i}</title><link>http://old.test/{kind}-{i}/</link>'
            f'<dc:creator>admin</dc:creator><content:encoded><![CDATA[{body}]]></content:encoded>'
            f'<excerpt:encoded><![CDATA[{words(dice, 20)}]]></excerpt:encoded><wp:post_id>{i}</wp:post_id>'
            f'<wp:post_date_gmt>20{10 + i % 15}-0{1 + i % 9}-11 08:00:00</wp:post_date_gmt>'
            f'<wp:post_name>{kind}-{i}</wp:post_name><wp:status>publish</wp:status><wp:post_type>{kind}</wp:post_type></item>')
    out.append('</channel></rss>')
    return ''.join(out).encode()


def photo(width, height, seed=1):
    """A JPEG of this size with detail in every block, made without a library."""
    dice = random.Random(seed)
    sizes = [0] * 16
    sizes[3] = 12  # twelve codes of four bits each, in the order of `kinds`
    dc, ac = list(range(12)), [0x00, 0x01, 0x02, 0x03, 0x04, 0x11, 0x12, 0x21, 0x31, 0x13, 0x22, 0x05]

    def number(value, bits):
        return f'{value if value > 0 else value + (1 << bits) - 1:0{bits}b}' if bits else ''

    def row():
        last, bits = [0, 0, 0], []
        for _ in range((width + 7) // 8):
            for part, reach in enumerate((180, 40, 40)):
                value = max(-reach, min(reach, last[part] + dice.randint(-14, 14)))
                step, last[part] = value - last[part], value
                size = abs(step).bit_length()
                bits.append(f'{dc.index(size):04b}' + number(step, size))
                for _ in range(9 if part == 0 else 2):
                    kind = dice.choice(ac[1:])
                    size = kind & 15
                    value = dice.randint(1 << size - 1, (1 << size) - 1) * dice.choice((1, -1))
                    bits.append(f'{ac.index(kind):04b}' + number(value, size))
                bits.append('0000')
        text = ''.join(bits)
        text += '1' * (-len(text) % 8)
        return int(text, 2).to_bytes(len(text) // 8, 'big').replace(b'\xff', b'\xff\x00')

    def part(mark, data):
        return b'\xff' + bytes([mark]) + struct.pack('>H', len(data) + 2) + data

    rows = [row() for _ in range(16)]
    scan = b''.join(rows[dice.randrange(16)] + b'\xff' + bytes([0xD0 + i % 8]) for i in range((height + 7) // 8))
    return (b'\xff\xd8' + part(0xDB, b'\0' + b'\x06' * 64)
            + part(0xC0, struct.pack('>BHHB', 8, height, width, 3) + b'\x01\x11\0\x02\x11\0\x03\x11\0')
            + part(0xC4, b'\0' + bytes(sizes) + bytes(dc)) + part(0xC4, b'\x10' + bytes(sizes) + bytes(ac))
            + part(0xDD, struct.pack('>H', (width + 7) // 8))
            + part(0xDA, b'\x03\x01\0\x02\0\x03\0\0\x3f\0') + scan[:-2] + b'\xff\xd9')


def drawing(width, height, kind, seed=1):
    """A PNG of this size, made without a library: a photo, a photo whose border can
    be seen through (cut-out), or a screenshot with even areas."""
    dice = random.Random(seed)
    channels = 4 if kind == 'cut-out' else 3
    rows = []
    if kind == 'screenshot':
        def line(*spans):
            row = bytearray(b'\xf7\xf8\xfa' * width)
            for left, right, color in spans:
                left, right = int(left * width), int(right * width)
                row[left * 3:right * 3] = bytes(color) * (right - left)
            return b'\0' + bytes(row)
        side, card, ink = (0, .2, (31, 41, 55)), (.25, .95, (255, 255, 255)), (55, 65, 81)
        while len(rows) < height:
            rows += [line(side)] * 16 + [line(side, card)] * 12
            for _ in range(6):  # lines of a text, ten pixels high
                marks = [(.27 + i * .005, .27 + i * .005 + dice.uniform(.001, .004), ink)
                         for i in range(dice.randint(60, 130))]
                rows += [line(side, card, *marks[i % 3::2]) for i in range(10)] + [line(side, card)] * 8
    else:
        # A few rows with noise, each a little lighter than the last, are quick to make.
        wave = [96 + 50 * math.sin(x * 19 / width) + 20 * math.sin(x / 37) for x in range(width)]
        noisy = [[bytes(int(w) + tint + dice.randint(-3, 3) for w in wave) for tint in (12, 0, -14)] for _ in range(32)]
        lighter = [bytes(min(255, value + more) for value in range(256)) for more in range(64)]
        clear = bytes(min(255, 4 * min(x, width - 1 - x)) for x in range(width))
        for y in range(height):
            row = bytearray(width * channels)
            for part, values in enumerate(noisy[dice.randrange(32)]):
                row[part::channels] = values.translate(lighter[y * 64 // height])
            if channels == 4:
                row[3::4] = clear
            rows.append(b'\0' + bytes(row))

    def part(name, data):
        return struct.pack('>I', len(data)) + name + data + struct.pack('>I', zlib.crc32(name + data))

    head = struct.pack('>IIBBBBB', width, height, 8, 6 if channels == 4 else 2, 0, 0, 0)
    return (b'\x89PNG\r\n\x1a\n' + part(b'IHDR', head)
            + part(b'IDAT', zlib.compress(b''.join(rows[:height]), 1)) + part(b'IEND', b''))


# --- The steps ------------------------------------------------------------------

class Run:
    """One binary with one site of `size` posts."""

    def __init__(self, binary, size, port, idle, folder, browser=None):
        self.size, self.idle, self.browser, self.results = size, idle, browser, {}
        self.server = Server(binary, os.path.join(folder, 'data'), port)
        self.owner = Client(port)

    def watch(self, name, work, count=1, from_start=False):
        """Costs of one of `count`. `from_start` adds what the process did before."""
        w = self.server.birth if from_start else Watch(self.server.pid).__enter__()
        for i in range(count):
            work(i)
        w.__exit__()
        found = {'cpu_ms': w.cpu * 1000 / count, 'peak_mb': w.peak / MB, 'after_mb': w.memory / MB}
        if w.instructions:
            found['minstr'] = w.instructions / 1e6 / count
        self.results[name] = found
        return w

    def rest(self, name, seconds, work=lambda: None):
        """Nothing happens, or `work` every five seconds as an open editor does."""
        with Watch(self.server.pid) as w:
            end = time.monotonic() + seconds
            while time.monotonic() < end:
                work()
                time.sleep(max(0, min(5, end - time.monotonic())))
        self.results[name] = {'cpu_ms_per_min': w.cpu * 60_000 / w.seconds, 'memory_mb': w.memory / MB,
                              'wakeups_per_s': w.wakeups / w.seconds}

    def import_(self, name, posts, pages, start=0):
        data, owner = export(posts, pages, start), self.owner

        def until(job, *states):
            while True:
                now = owner.call('GET', f'{API}/imports/{job}')
                if now['state'] in states:
                    return
                if now['state'] in ('failed', 'cancelled'):
                    sys.exit(f"import {now['state']}: {now.get('problem')}")
                time.sleep(0.05)

        def work(_):
            job = owner.upload(f'{API}/sites/{self.site}/imports', 'old.xml', data)['id']
            until(job, 'review')
            owner.call('POST', f'{API}/imports/{job}/run', {})
            until(job, 'done')
            self.settle()
        self.watch(name, work)

    def settle(self):
        """Until the published site is up to date."""
        while self.owner.call('GET', f'{API}/publish/status')['state'] == 'building':
            time.sleep(0.02)

    def run(self, steps):
        try:
            for step in steps:
                getattr(self, step)()
            return self.results
        finally:
            self.server.stop()

    def seed(self):
        """A new install, the blog starter, and the posts and pages."""
        self.first = self.server.start()
        self.results['first start'] = {'ms': self.first[0] * 1000, 'cpu_ms': self.first[1] * 1000}
        owner = self.owner.sign_in(first=True)
        time.sleep(3)
        self.results['after the first sign-in'] = {'memory_mb': usage(self.server.pid).memory / MB}
        owner.call('POST', f'{API}/pages', {'title': 'Garden', 'starter': 'blog'})
        self.site = owner.call('GET', f'{API}/sites')['sites'][0]['id']
        for page in owner.call('GET', f'{API}/pages')['pages']:
            owner.call('POST', f"{API}/pages/{page['id']}/publish")
        if self.size > 3:
            self.import_('import', self.size, self.size // 10)
        pages = owner.call('GET', f'{API}/pages')['pages']
        self.home = next(p['id'] for p in pages if not p['slug'])
        self.page = next(p['id'] for p in pages if p['slug'] == 'about')
        collections = owner.call('GET', f'{API}/sites/{self.site}/collections')['collections']
        self.posts = next(c['id'] for c in collections if c['slug'] == 'posts')
        rows = owner.call('GET', f'{API}/collections/{self.posts}/items?limit=20')['items']
        self.post = rows[0]['id']

    def start(self):
        """Again, with everything there. The best of three."""
        found = []
        for _ in range(3):
            self.server.stop()
            found.append(self.server.start())
        self.results['start'] = {'ms': min(f[0] for f in found) * 1000, 'cpu_ms': min(f[1] for f in found) * 1000}
        time.sleep(2)

    def quiet(self):
        self.rest('idle', self.idle)

    def open(self):
        """Somebody has a page open and looks at it."""
        ask = f'{API}/pages/{self.home}/presence?client=footprint'
        self.rest('idle, editor open', self.idle, lambda: self.owner.call('GET', ask))

    def visit(self):
        visitor = Client(self.owner.port)

        def get(path):
            def work(_):
                status, data = visitor.raw('GET', path)
                assert status == 200, (path, status, data[:200])
            return work
        self.watch('visitor, page', get('/'), 1000)
        self.watch('visitor, API list', get('/api/v1/collections/posts/items?limit=20'), 300)
        # Matches few, so the whole list is gone through.
        self.watch('visitor, API filter', get('/api/v1/collections/posts/items?filter%5Btitle%5D%5Bcontains%5D=zzzz'), 30)

    def edit(self):
        owner, page = self.owner, f'{API}/pages/{self.home}'
        self.watch('sign in', lambda _: Client(owner.port).sign_in(), 5)
        self.watch('Home', lambda _: owner.call('GET', f'{API}/sites/{self.site}/desk'), 30)
        self.watch('the bell', lambda _: owner.call('GET', f'{API}/notifications'), 30)
        self.watch('open page', lambda _: (owner.call('GET', page), owner.call('GET', page + '/canvas')), 10)
        self.watch('checks of a page', lambda _: owner.call('GET', page + '/checks'), 10)
        self.watch('preview of a page', lambda _: owner.raw('GET', page + '/preview'), 10)
        self.watch('checks of a post', lambda _: owner.call('GET', f'{API}/items/{self.post}/checks'), 10)
        link = owner.call('POST', f'{API}/pages/{self.home}/preview-links', {'days': 1})['url']
        shown, guest = '/' + link.split('/', 3)[3].rstrip('/') + '/_page/', Client(owner.port)
        assert guest.raw('GET', shown)[0] == 200, shown
        self.watch('guest, page', lambda _: guest.raw('GET', shown), 10)
        self.watch('save', self._save, 100)

        def publish(i):
            self._save(i)
            owner.call('POST', f'{API}/items/{self.post}/publish')
            self.settle()
        publish(-1)
        self.watch('publish a post', publish, 5)

    def _save(self, i):
        self.owner.call('PATCH', f'{API}/items/{self.post}', {'set': {'title': f'Title {i}'}})

    def pictures(self):
        """Photographs of 12 megapixels, one after the other and four at a time."""
        shots = [photo(4000, 3000, seed) for seed in range(8)]
        put = lambda i, who=None: (who or self.owner).upload(f'{API}/media', f'photo-{i}.jpg', shots[i])
        self.watch('picture', put, 3)

        def four(_):
            tasks = []
            for i in range(3, 7):
                other = Client(self.owner.port)
                other.cookies = dict(self.owner.cookies)
                tasks.append(threading.Thread(target=put, args=(i, other)))
            for task in tasks:
                task.start()
            for task in tasks:
                task.join()
        self.watch('4 pictures at once', four)

    def drawings(self):
        """PNGs, which stay PNGs: each row is tried in five ways to find the one that
        packs best. The last step, so that it changes no number of the others."""
        for kind, width, height in (('photo', 3000, 2000), ('cut-out', 2000, 1500), ('screenshot', 1200, 800)):
            shots = [drawing(width, height, kind, seed) for seed in range(4)]
            self.watch(f'PNG, {kind}', lambda i: self.owner.upload(f'{API}/media', f'{kind}-{i}.png', shots[i]), 4)

    def full(self):
        """A start with everything there and nothing to do, then one that makes the
        whole site from nothing."""
        def built(_):
            while not os.path.exists(os.path.join(self.server.data, 'public', 'index.html')):
                time.sleep(0.02)
            time.sleep(0.5)
            self.settle()
        for name in ('start, until all is checked', 'publish everything'):
            self.server.stop()
            if name == 'publish everything':
                shutil.rmtree(os.path.join(self.server.data, 'public'))
            self.server.start(watch=True)
            self.watch(name, built, from_start=True)

    def editor(self):
        """The other side, in a real browser. Only when one is named."""
        if not self.browser:
            return
        job = {'base': f'http://localhost:{self.owner.port}', 'cookies': self.owner.cookies,
               'page': self.home, 'other': self.page, 'item': self.post, 'idle': self.idle}
        script = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'footprint-editor.mjs')
        done = subprocess.run(['node', script, self.browser, json.dumps(job)], capture_output=True, text=True)
        if done.returncode:
            sys.exit(f'the editor in the browser: {done.stderr.strip()}')
        self.results.update(json.loads(done.stdout))

    def after(self):
        """A working day in short, then a rest: what does it keep?"""
        self.import_('import into it', 500, 0, start=1_000_000)
        for i in range(20):
            self._save(i)
            self.owner.call('POST', f'{API}/items/{self.post}/publish')
        self.pictures_again()
        self.settle()
        # The allocator of macOS gives back what is free only after a while.
        for wait in (5, 120):
            time.sleep(wait)
            self.results[f'{wait} s after work'] = {'memory_mb': usage(self.server.pid).memory / MB}

    def pictures_again(self):
        for seed in (20, 21):
            self.owner.upload(f'{API}/media', f'late-{seed}.jpg', photo(3000, 2000, seed))


STEPS = ['seed', 'start', 'quiet', 'open', 'visit', 'edit', 'editor', 'pictures', 'full', 'after', 'drawings']


# --- Report ---------------------------------------------------------------------

def spread(values):
    middle = statistics.median(values)
    text = f'{middle:.3g}' if middle < 100 else f'{middle:.0f}'
    if len(values) > 1 and middle:
        text += f' ±{(max(values) - min(values)) / 2 / middle * 100:.0f}%'
    return text


def table(all_, names):
    lines = [f"| {'step':<34} | {'what':<14} | " + ' | '.join(f'{n:>16}' for n in names) + ' |',
             '|' + '|'.join('-' * n for n in (36, 16, *[18] * len(names))) + '|']
    for (step, what) in dict.fromkeys(key for name in names for key in all_[name]):
        cells = [spread(all_[n][step, what]) if (step, what) in all_[n] else '' for n in names]
        lines.append(f'| {step:<34} | {what:<14} | ' + ' | '.join(f'{c:>16}' for c in cells) + ' |')
    return '\n'.join(lines)


def check(found, budgets, system=sys.platform):
    """Every budget is a ceiling, and one that was not measured fails too. A system
    that counts in another way can have a ceiling of its own, with the reason."""
    ok = True
    for step, limits in budgets.items():
        limits = dict(limits)
        own = limits.pop('linux', {})
        if own and not own.get('why'):
            sys.exit(f'{step}: the ceiling for Linux needs a reason')
        if system == 'linux':
            limits.update((what, most) for what, most in own.items() if what != 'why')
        for what, most in limits.items():
            values = found.get((step, what))
            if not values:
                print(f'  not measured: {step}, {what}')
                ok = False
            elif statistics.median(values) > most:
                print(f'  over: {step}, {what}: {statistics.median(values):.4g}, at most {most}')
                ok = False
    return ok


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument('binary')
    args.add_argument('--versus', help='another binary, measured in turns with the first')
    args.add_argument('--sizes', default='3,1000', help='posts of each site; 3:quiet ends that one after the step quiet')
    args.add_argument('--steps', default=','.join(STEPS), help='always begins with seed')
    args.add_argument('--idle', type=int, default=10, help='seconds of rest')
    args.add_argument('--browser', help='a Chromium, to measure the editor in it too')
    args.add_argument('--rounds', type=int, default=1)
    args.add_argument('--port', type=int, default=0, help='any free one')
    args.add_argument('--budgets', help='JSON with a ceiling for each number')
    args.add_argument('--out', help='write the numbers as JSON')
    args.add_argument('--keep', action='store_true', help='leave the data folders')
    args = args.parse_args()
    names = {'new' if args.versus else 'measured': args.binary, **({'old': args.versus} if args.versus else {})}
    names = {name: os.path.abspath(path) for name, path in names.items()}
    found = {name: {} for name in names}
    for name, path in names.items():
        found[name]['binary', 'mb'] = [os.path.getsize(path) / MB]
    for turn in range(args.rounds):
        for size, _, last in (one.partition(':') for one in args.sizes.split(',')):
            size, steps = int(size), args.steps.split(',')
            if last:
                steps = steps[:steps.index(last) + 1]
            # The other one goes first every second time.
            for name in list(names)[::1 if turn % 2 == 0 else -1]:
                folder = tempfile.mkdtemp(prefix='gesso-footprint-')
                try:
                    run = Run(names[name], size, free_port(args.port), args.idle, folder, args.browser)
                    for step, numbers in run.run(steps).items():
                        for what, value in numbers.items():
                            found[name].setdefault((f'{size}: {step}', what), []).append(value)
                finally:
                    if args.keep:
                        print(folder, file=sys.stderr)
                    else:
                        shutil.rmtree(folder, ignore_errors=True)
                print(f'round {turn + 1}, {size} posts, {name}: done', file=sys.stderr)
    print(f'{platform.platform()}, {os.cpu_count()} cores, load {os.getloadavg()[0]:.1f}, {args.rounds} round(s)\n')
    print(table(found, list(names)))
    if args.out:
        nested = {}
        for name, numbers in found.items():
            for (step, what), values in numbers.items():
                nested.setdefault(name, {}).setdefault(step, {})[what] = values
        with open(args.out, 'w') as f:
            json.dump(nested, f, indent=1)
    if args.budgets:
        with open(args.budgets) as f:
            budgets = json.load(f)
        ok = check(found[next(iter(names))], budgets)
        print('\nbudgets:', 'kept' if ok else 'NOT KEPT')
        sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
