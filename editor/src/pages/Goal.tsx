import type { ComponentChildren, JSX } from 'preact';
import { useState } from 'preact/hooks';
import { Button, Input } from '../ui/controls';
import { t } from '../words';

type Picker = typeof import('../richtext/LinkPicker').LinkPicker;
export interface Chosen {
  href: string;
  label: string;
}

const load = (): Promise<{ LinkPicker: Picker }> => {
  const url = './linkPicker.js';
  return import.meta.env.DEV ? import('../richtext/LinkPicker') : import(/* @vite-ignore */ url);
};

/** A button that lets people choose a page, an item or a file by its name. */
export function PickLink({ children, choose, type, ...button }: {
  children: ComponentChildren;
  choose: (link: Chosen) => void;
  /** To write an address by hand instead. */
  type?: () => void;
  disabled?: boolean;
  'aria-label'?: string;
}) {
  const [open, setOpen] = useState<Picker>();
  const [failed, fail] = useState(false);
  const Picker = open;
  const close = () => setOpen(undefined);
  return (
    <>
      <Button {...button} onClick={() => {
        fail(false);
        load().then((mod) => setOpen(() => mod.LinkPicker), () => (type ? type() : fail(true)));
      }}>{children}</Button>
      {failed && <small class="field-error" role="alert">{t('pages.Goal.the_list_of_pages_could')}</small>}
      {Picker && (
        <Picker onClose={close} onPick={(link) => {
          close();
          choose(link);
        }} onType={type && (() => {
          close();
          type();
        })} />
      )}
    </>
  );
}

/** Where a link leads: chosen by name, or typed for somewhere else. */
export function Goal({ name, value, input, change, disabled }: {
  name: string;
  value: string;
  input: JSX.IntrinsicElements['input'];
  /** The label is what was chosen is called, and empty for what was typed. */
  change: (href: string, label: string) => void;
  disabled?: boolean;
}) {
  return (
    <span class="ap-goal">
      <Input aria-label={name} placeholder={t('pages.Goal.about_or_https')} value={value} disabled={disabled} onInput={(e) => change(e.currentTarget.value, '')} {...input} />
      <PickLink aria-label={t('pages.Goal.choose_a_page_for', { name: name.toLowerCase() })} disabled={disabled} choose={({ href, label }) => change(href, label)}>{t('pages.Goal.choose')}</PickLink>
    </span>
  );
}
