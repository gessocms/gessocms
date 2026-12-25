import type { ComponentChildren, JSX } from 'preact';
import { useState } from 'preact/hooks';
import { loadMediaPicker } from '../media/load';
import { Button, Input } from '../ui/controls';
import { messageOf } from '../api/message';
import { announce } from '../ui/notice';
import type { FieldErrors } from '../ui/fieldErrors';
import { LOOK, type Data } from './Appearance';
import { Goal } from './Goal';
import { t } from '../words';

function Check({ checked, onChange, children }: { checked: boolean; onChange: (on: boolean) => void; children: ComponentChildren }) {
  return (
    <label class="check">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.currentTarget.checked)} />
      <span>{children}</span>
    </label>
  );
}

type Picker = typeof import('../media/MediaPicker').MediaPicker;

/** The picture that stands for the name of the site. */
function Logo({ src, change }: { src?: string; change: (src: string | undefined) => void }) {
  const [Media, open] = useState<Picker | null>(null);
  const choose = () => void loadMediaPicker().then((m) => open(() => m.MediaPicker), (cause) => announce(messageOf(cause)));
  return (
    <div class="ap-field ap-logo">
      <span id="ap-logo">{t('pages.SiteHeader.logo')}</span>
      <div class="ap-row" role="group" aria-labelledby="ap-logo">
        {src && <img src={src} alt="" />}
        <Button onClick={choose}>{src ? t('pages.SiteHeader.change_the_logo') : t('pages.SiteHeader.choose_a_logo')}</Button>
        {src && <Button onClick={() => change(undefined)}>{t('pages.SiteHeader.remove_the_logo')}</Button>}
      </div>
      <small>{src ? t('pages.SiteHeader.it_stands_in_place_of') : t('pages.SiteHeader.without_one_the_site_name')}</small>
      {Media && <Media onPick={(image) => { change(image.src); open(null); }} onClose={() => open(null)} />}
    </div>
  );
}

/** What Gesso draws around every page besides the links: the bar on top and the footer. */
export function SiteHeader({ draft, current, change, errors, goal }: {
  draft: Data;
  /** False on a site from before, which shows its menu as a plain list of links. */
  current: boolean;
  change: (draft: Data) => void;
  errors: FieldErrors;
  /** What the field for the address of the button carries, and what is said below it. */
  goal: { props: JSX.IntrinsicElements['input']; note: ComponentChildren };
}) {
  if (!current)
    return (
      <div class="ap-note">
        <strong>{t('pages.SiteHeader.your_menu_is_a_plain')}</strong>
        <p>
          {t('pages.SiteHeader.gesso_can_put_it_in')}
        </p>
        <Button onClick={() => change({ ...draft, look: LOOK, header: { show: true, center: false, line: true } })}>
          {t('pages.SiteHeader.use_the_site_header')}
        </Button>
      </div>
    );
  const header = draft.header ?? { show: draft.links.length > 0, center: false, line: false };
  const footer = draft.footer ?? { show: false, text: '', menu: false };
  const setHeader = (part: Partial<typeof header>) => change({ ...draft, header: { ...header, ...part } });
  const setFooter = (part: Partial<typeof footer>) => change({ ...draft, footer: { ...footer, ...part } });
  const button = header.button ?? { label: '', href: '' };
  const setButton = (part: Partial<typeof button>) => {
    const next = { ...button, ...part };
    setHeader({ button: next.label || next.href ? next : undefined });
  };
  return (
    <>
      <section class="ap-part" id="menu-header">
        <h2>{t('pages.SiteHeader.header')}</h2>
        <Check checked={header.show} onChange={(show) => setHeader({ show })}>
          {t('pages.SiteHeader.show_the_site_name_and')}
        </Check>
        {header.show && (
          <>
            <Logo src={header.logo} change={(logo) => setHeader({ logo })} />
            <Check checked={header.center} onChange={(center) => setHeader({ center })}>{t('pages.SiteHeader.center_the_name_above_the')}</Check>
            <Check checked={header.line} onChange={(line) => setHeader({ line })}>{t('pages.SiteHeader.line_under_the_header')}</Check>
            {((draft.own ?? draft.design)?.dark === 'choice' || header.modes) && <Check checked={!!header.modes} onChange={(modes) => setHeader({ modes: modes || undefined })}>{t('pages.SiteHeader.switch_between_light_and_dark')}</Check>}
            {draft.several && <Check checked={!!header.languages} onChange={(languages) => setHeader({ languages: languages || undefined })}>{t('pages.SiteHeader.links_to_the_other_languages')}</Check>}
            <div class="ap-pair">
              <label>
                {t('pages.SiteHeader.header_button_label')}
                <Input
                  placeholder={t('pages.SiteHeader.button_label_like_book_a')}
                  maxLength={60}
                  value={button.label}
                  onInput={(e) => setButton({ label: e.currentTarget.value })}
                  {...errors.at('header.label')}
                />
                {errors.note('header.label')}
              </label>
              <div>
                <span aria-hidden="true">{t('pages.SiteHeader.header_button_destination')}</span>
                <Goal name={t('pages.SiteHeader.header_button_destination')} value={button.href} input={goal.props}
                  change={(href, label) => setButton({ href: href.trim(), label: button.label || label.slice(0, 60) })}
                />
                {goal.note}
              </div>
            </div>
          </>
        )}
      </section>
      <section class="ap-part" id="menu-footer">
        <h2>{t('pages.SiteHeader.footer')}</h2>
        <Check checked={footer.show} onChange={(show) => setFooter({ show })}>{t('pages.SiteHeader.show_a_footer_with_the')}</Check>
        {footer.show && (
          <>
            <label class="ap-field">
              {t('pages.SiteHeader.footer_text')}
              <Input
                placeholder={t('pages.SiteHeader.a_line_about_you_or')}
                maxLength={300}
                value={footer.text}
                onInput={(e) => setFooter({ text: e.currentTarget.value })}
              />
            </label>
            <Check checked={footer.menu} onChange={(menu) => setFooter({ menu })}>{t('pages.SiteHeader.repeat_the_menu_in_the')}</Check>
          </>
        )}
      </section>
    </>
  );
}
