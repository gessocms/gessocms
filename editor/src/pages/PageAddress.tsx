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
import { Problem } from '../ui/loaded';
import { t } from '../words';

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
  return t('pages.PageAddress.visitors_find_this_page_at', { path, path2: live.path });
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
    <Dialog title={template ? t('pages.PageAddress.rename') : t('pages.PageAddress.rename_or_change_address')} class="address-form" onDismiss={dismiss}>
      <form onSubmit={save}>
        <label>
          {t('pages.PageAddress.title')}
          <Input
            value={title}
            disabled={busy}
            onInput={(event) => setTitle(event.currentTarget.value)}
            {...errors.at('title')}
          />
        </label>
        {errors.note('title')}
        {!template && <label>
          {t('pages.PageAddress.address')}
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
            ? t('pages.PageAddress.only_people_who_edit_the')
            : home
            ? t('pages.PageAddress.this_is_the_home_page')
            : note || t('pages.PageAddress.lowercase_letters_numbers_and_hyphens')}
        </p>
        {errors.rest()}
        <div class="confirm-actions">
          <Button disabled={busy} onClick={dismiss}>
            {t('pages.PageAddress.cancel')}
          </Button>
          <Button variant="primary" type="submit" disabled={busy || !changed}>
            {busy ? t('pages.PageAddress.saving') : t('pages.PageAddress.save')}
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
    <Dialog title={t('pages.PageAddress.make_home_page')} class="address-form" onDismiss={() => !busy && answer()}>
      {failed ? (
        <Problem>{t('pages.PageAddress.couldnt_check_where_this_page')}</Problem>
      ) : !live ? (
        <p role="status">{t('pages.PageAddress.checking_the_live_site')}</p>
      ) : live.home ? (
        <p>{t('pages.PageAddress.is_the_home_page_already', { name: page.name })}</p>
      ) : !live.path ? (
        <p>{t('pages.PageAddress.publish_first_only_a_page', { name: page.name })}</p>
      ) : (
        <>
          <p>{t('pages.PageAddress.visitors_who_open_your_site', { name: page.name })}</p>
          <p>
            {live.front !== null && t('pages.PageAddress.goes_back_to_an_address', { front: live.front })}
            {t('pages.PageAddress.links_to_keep_working_and', { path: live.path })}
          </p>
        </>
      )}
      {errors.rest()}
      <div class="confirm-actions">
        <Button disabled={busy} onClick={() => answer()}>
          {ready ? t('pages.PageAddress.cancel') : t('pages.PageAddress.close')}
        </Button>
        {ready && (
          <Button variant="primary" disabled={busy} onClick={go}>
            {busy ? t('pages.PageAddress.one_moment') : t('pages.PageAddress.make_home_page')}
          </Button>
        )}
      </div>
    </Dialog>
  );
}
