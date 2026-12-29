import { useState } from 'preact/hooks';
import { withApproval } from '../pages/approvals';
import { can } from '../state/role';
import { Goal } from '../pages/Goal';
import type { Tongue } from '../pages/liveApi';
import { MenuLinks } from '../pages/MenuLinks';
import { Button, Input } from '../ui/controls';
import { useFieldErrors } from '../ui/fieldErrors';
import { Skeleton } from '../ui/kit';
import { LoadError, useLoaded } from '../ui/loaded';
import { announce } from '../ui/notice';
import { useUnsaved } from '../ui/unsaved';
import { readAround, saveAround, type Around } from './api';
import '../pages/appearance.css';
import { t } from '../words';

/** The menu, the button of the header and the text of the footer in one of the other languages. */
export function MenuWords({ siteId, tongue, main }: { siteId: string; tongue: Tongue; main: Tongue }) {
  const { value, error, reload, set } = useLoaded((signal) => readAround(siteId, tongue.lang, signal), [siteId, tongue.lang]);
  if (error) return <LoadError retry={reload}>{t('languages.Languages.failed')}</LoadError>;
  if (!value) return <Skeleton rows label={t('languages.Languages.loading')} />;
  return <Form key={value.revision} {...{ siteId, tongue, main, value, set }} />;
}

function Form({ siteId, tongue, main, value, set }: { siteId: string; tongue: Tongue; main: Tongue; value: Around; set: (value: Around) => void }) {
  const [own, change] = useState(value.own);
  const [busy, wait] = useState(false);
  const errors = useFieldErrors();
  const dirty = JSON.stringify(own) !== JSON.stringify(value.own);
  useUnsaved(dirty);
  const edit = (part: Partial<Around['own']>) => {
    errors.clear();
    change({ ...own, ...part });
  };
  async function save() {
    wait(true);
    errors.clear();
    const { links, button, footer } = own;
    try {
      const words = { revision: value.revision, links, button: button?.label || button?.href ? button : undefined, footer: footer?.trim() ? footer : undefined };
      const done = await withApproval('publish', { siteId, kind: 'menu.words', change: { lang: tongue.lang, words }, sent: () => change(value.own) }, (headers) => saveAround(siteId, tongue.lang, words, headers));
      if (done) {
        set(done.value);
        announce(t('languages.MenuWords.saved'));
      }
    } catch (cause) {
      errors.fail(cause);
    }
    wait(false);
  }
  const { original } = value;
  const button = own.button ?? value.button ?? { label: '', href: '' };
  const side = { lang: tongue.lang, dir: tongue.rtl ? 'rtl' : 'ltr' } as const;
  return (
    <form class="appearance lang-form" onSubmit={(e) => { e.preventDefault(); void save(); }}>
      <label class="check">
        <input type="checkbox" checked={!own.links} disabled={busy} onChange={(e) => edit({ links: e.currentTarget.checked ? undefined : value.links })} />
        <span>{t('languages.MenuWords.follow', { name: main.name })}<small>{t('languages.MenuWords.follow_how')}</small></span>
      </label>
      {own.links
        ? <fieldset disabled={busy}><MenuLinks draft={{ revision: 0, theme: null, links: own.links }} change={({ links }) => edit({ links })} errors={errors} goal={(field) => ({ props: errors.at(field), note: errors.note(field) })} /></fieldset>
        : value.links.length ? <ul class="lang-menu" {...side}>{value.links.map((link, at) => <li key={at} class={link.depth ? 'is-under' : ''}>{link.label}</li>)}</ul>
        : <p>{original.links.length ? t('languages.MenuWords.none_yet') : t('languages.MenuWords.no_menu')}</p>}
      {original.button && <fieldset disabled={busy} class="lang-pair">
        <label>{t('languages.MenuWords.button', { label: original.button.label })}
          <Input maxLength={60} {...side} value={button.label} onInput={(e) => edit({ button: { ...button, label: e.currentTarget.value } })} {...errors.at('button.label')} />
          {errors.note('button.label')}
        </label>
        <div>
          <span aria-hidden="true">{t('languages.MenuWords.button_leads')}</span>
          <Goal name={t('languages.MenuWords.button_leads')} value={button.href} input={errors.at('button.href')} change={(href) => edit({ button: { ...button, href: href.trim() } })} />
          {errors.note('button.href')}
        </div>
      </fieldset>}
      {original.footer !== null && <label>{t('pages.SiteHeader.footer_text')}
        <Input maxLength={300} {...side} dir={own.footer ? side.dir : undefined} disabled={busy} value={own.footer ?? ''} placeholder={original.footer} onInput={(e) => edit({ footer: e.currentTarget.value || undefined })} {...errors.at('footer')} />
        {errors.note('footer')}
      </label>}
      <div class="settings-actions">
        <Button variant="primary" type="submit" disabled={busy || !dirty}>{busy ? t('pages.Site.saving') : can('publish') ? t('languages.MenuWords.save') : t('pages.ApprovalDialog.send_for_review')}</Button>
        {errors.rest()}
      </div>
    </form>
  );
}
