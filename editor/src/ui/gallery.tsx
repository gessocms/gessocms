/** Every part of the interface in each of its states. Opens at /editor/kit.html with `npm run dev`. */
import { render } from 'preact';
import { useState } from 'preact/hooks';
import '../styles.css';
import { Button, Dialog, Input, Select, Table } from './controls';
import { Badge, Card, Empty, Field, Skeleton, TabList } from './kit';
import { LoadError } from './loaded';
import { Menu } from './Menu';
import { announce, Notices } from './notice';
import { applyTheme, savedTheme, type Theme } from './theme';
import { saveTheme } from './themeChoice';

const COLORS = ['ink', 'muted', 'bg', 'surface', 'wash', 'wash-strong', 'line', 'line-strong', 'signal', 'accent', 'accent-wash', 'good', 'good-wash', 'warn', 'warn-wash', 'bad', 'bad-wash', 'plan', 'plan-wash'];

function Gallery() {
  const [theme, setTheme] = useState(savedTheme);
  const [tab, setTab] = useState<'one' | 'two'>('one');
  const [asking, ask] = useState(false);
  return (
    <main style="max-width:960px;margin:0 auto;padding:24px;display:grid;gap:32px">
      <header style="display:flex;flex-wrap:wrap;gap:16px;align-items:end;justify-content:space-between">
        <h1 style="margin:0">UI kit</h1>
        <Field label="Look">{(props) => (
          <Select {...props} value={theme} onChange={(event) => {
            const next = event.currentTarget.value as Theme;
            saveTheme(next);
            setTheme(next);
          }}>
            <option value="system">As this device</option><option value="light">Light</option><option value="dark">Dark</option>
          </Select>
        )}</Field>
      </header>
      <section style="display:grid;grid-template-columns:repeat(auto-fill,minmax(110px,1fr));gap:12px">
        {COLORS.map((name) => <div key={name}><i style={`display:block;height:40px;border:1px solid var(--line);border-radius:8px;background:var(--${name})`} /><small>{name}</small></div>)}
      </section>
      <section style="display:flex;flex-wrap:wrap;gap:8px">
        <Button variant="primary">Publish</Button><Button>Save a copy</Button><Button variant="ghost">Cancel</Button><Button variant="danger">Delete</Button>
        <Button variant="primary" disabled>Publish</Button><Button disabled>Save a copy</Button>
        <Menu label="More"><button type="button">Rename</button><button type="button">Copy</button><hr /><button type="button" class="danger">Delete</button></Menu>
        <Button onClick={() => ask(true)}>Open a dialog</Button>
        <Button onClick={() => announce({ text: '3 posts are in the trash.', action: { label: 'Undo', run: () => announce('They are back.') } })}>Show a message</Button>
      </section>
      <section style="display:flex;flex-wrap:wrap;gap:8px"><Badge>Draft</Badge><Badge tone="good">Published</Badge><Badge tone="warn">Changes not published</Badge><Badge tone="plan">2 May, 09:00</Badge><Badge tone="bad">Failed</Badge></section>
      <Card>
        <div style="display:grid;gap:16px">
          <Field label="Name" help="Visitors see it at the top.">{(props) => <Input {...props} placeholder="Rosa Flowers" />}</Field>
          <Field label="Web address" error="Another page has this address.">{(props) => <Input {...props} value="/prices" readOnly />}</Field>
          <Field label="Order">{(props) => <Select {...props}><option>Newest first</option></Select>}</Field>
        </div>
      </Card>
      <TabList label="Views" tabs={[{ id: 'one', label: 'Colours' }, { id: 'two', label: 'Fonts' }]} open={tab} onOpen={setTab}>
        {tab === 'one' ? 'The first view.' : 'The second view.'}
      </TabList>
      <Table caption="Messages">
        <thead><tr><th scope="col">From</th><th scope="col">Message</th></tr></thead>
        <tbody><tr><td>Will</td><td>Are you open on Monday?</td></tr></tbody>
      </Table>
      <Empty title="No posts yet" action={<Button variant="primary">Write the first post</Button>}>It stays a draft until you publish it.</Empty>
      <Skeleton label="Loading posts" />
      <LoadError retry={() => {}}>The posts did not load.</LoadError>
      {asking && <Dialog title="Delete this post?" onDismiss={() => ask(false)}><p>It goes to the trash.</p><Button onClick={() => ask(false)}>Keep it</Button> <Button variant="danger">Delete</Button></Dialog>}
      <Notices />
    </main>
  );
}

applyTheme();
render(<Gallery />, document.getElementById('app')!);
