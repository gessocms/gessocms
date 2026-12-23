import { render, type VNode } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { can } from '../state/role';
import { Button, Dialog, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { useUnsaved } from '../ui/unsaved';
import { withApproval } from './approvals';
import { MAX_SLUG_LEN, runPatchPage } from './flow';
import { livePage, makeHome, type LivePage } from './liveApi';
import './page-address.css';

export interface PageRef {
  id: string;
  name: string;
  /** Null for an item template, which has a name and no address. */
  slug: string | null;
  siteId?: string;
}
export type Renamed = { name: string; slug: string };

/** Show a dialog above everything else until it answers. */
function ask<T>(view: (answer: (value?: T) => void) => VNode): Promise<T | undefined> {
  const place = document.body.appendChild(document.createElement('div'));
  return new Promise((resolve) => {
    const answer = (value?: T) => {
      render(null, place);
      place.remove();
      resolve(value);
    };
    render(view(answer), place);
  });
}

/** Resolves to the new title and address, or `undefined` when nothing was changed. */
export const renamePage = (page: PageRef) => ask<Renamed>((answer) => <Rename page={page} answer={answer} />);
/** Resolves to `true` when the page is the front of the site now. */
export const makeHomePage = (page: PageRef) => ask<boolean>((answer) => <MakeHome page={page} answer={answer} />);

const pathOf = (slug: string) => (slug ? `/${slug}/` : '/');

/** What a new address means for people who know the page by its present one. */
export function addressNote(live: LivePage | undefined, slug: string): string {
  const path = pathOf(slug.trim());
  if (!live?.path || live.path === path) return '';
  return `Visitors find this page at ${path} once you publish it again. ${live.path} will lead there.`;
}

function useLivePage(id: string) {
  const [live, setLive] = useState<LivePage>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    void livePage(id).then(setLive, () => fail(true));
  }, [id]);
  return { live, failed };
}

function Rename({ page, answer }: { page: PageRef; answer: (value?: Renamed) => void }) {
  const [title, setTitle] = useState(page.name);
  const template = page.slug === null;
  const old = page.slug ?? '';
  const [slug, setSlug] = useState(old);
  const [busy, wait] = useState(false);
  const { live } = useLivePage(page.id);
  const changed = title.trim() !== page.name || slug.trim() !== old;
  const { mayClose } = useUnsaved(changed);
  const errors = useFieldErrors();
  const home = !old;
  const note = addressNote(live, slug);
  const dismiss = () => {
    if (!busy && mayClose()) answer();
  };

  async function save(event: Event) {
    event.preventDefault();
    if (busy || !changed) return;
    wait(true);
    errors.clear();
    try {
      const saved = await runPatchPage(
        page.id,
        { ...(title.trim() !== page.name && { title }), ...(slug.trim() !== old && { slug }) },
        { allowed: can('edit'), cookie: document.cookie, post: fetch },
      );
      answer({ name: saved.name, slug: saved.slug });
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }

  return (
    <Dialog title={template ? 'Rename' : 'Rename or change address'} class="address-form" onDismiss={dismiss}>
      <form onSubmit={save}>
        <label>
          Title
          <Input
            value={title}
            disabled={busy}
            onInput={(event) => setTitle(event.currentTarget.value)}
            {...errors.at('title')}
          />
        </label>
        {errors.note('title')}
        {!template && <label>
          Address
          <span class="address-path">
            <span aria-hidden="true">/</span>
            <Input
              value={slug}
              maxLength={MAX_SLUG_LEN}
              disabled={busy || home}
              autoCapitalize="none"
              spellcheck={false}
              onInput={(event) => setSlug(event.currentTarget.value)}
              {...errors.at('slug', 'address-note')}
            />
          </span>
        </label>}
        {errors.note('slug')}
        <p id="address-note">
          {template
            ? 'Only people who edit the site see this name.'
            : home
            ? 'This is the home page. It gets an address of its own when another page becomes the home page.'
            : note || 'Lowercase letters, numbers and hyphens.'}
        </p>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>
            Cancel
          </Button>
          <Button variant="primary" type="submit" disabled={busy || !changed}>
            {busy ? 'Saving…' : 'Save'}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function MakeHome({ page, answer }: { page: PageRef; answer: (value?: boolean) => void }) {
  const { live, failed } = useLivePage(page.id);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();

  async function go() {
    wait(true);
    errors.clear();
    try {
      const change = page.siteId ? { siteId: page.siteId, kind: 'page.home' as const, targetId: page.id } : null;
      const done = await withApproval('publish', change, (headers) => makeHome(page.id, headers));
      answer(!!done);
    } catch (cause) {
      errors.fail(cause);
      wait(false);
    }
  }

  const ready = !!live?.path && !live.home;
  return (
    <Dialog title="Make home page" class="address-form" onDismiss={() => !busy && answer()}>
      {failed ? (
        <p role="alert">Couldn’t check where this page is live. Close this and try again.</p>
      ) : !live ? (
        <p role="status">Checking the live site…</p>
      ) : live.home ? (
        <p>“{page.name}” is the home page already.</p>
      ) : !live.path ? (
        <p>Publish “{page.name}” first. Only a page that visitors can see can become the home page.</p>
      ) : (
        <>
          <p>Visitors who open your site will see “{page.name}”, as it was last published.</p>
          <p>
            {live.front !== null && `“${live.front}” goes back to an address of its own. `}
            Links to {live.path} keep working and lead to the front page.
          </p>
        </>
      )}
      {errors.rest()}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={() => answer()}>
          {ready ? 'Cancel' : 'Close'}
        </Button>
        {ready && (
          <Button variant="primary" disabled={busy} onClick={go}>
            {busy ? 'One moment…' : 'Make home page'}
          </Button>
        )}
      </div>
    </Dialog>
  );
}
