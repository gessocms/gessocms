import type { ComponentChildren, InputHTMLAttributes } from 'preact';
import { t } from '../words';

/** A password that can be read while it is typed. The button stands beside the label, so that it is no part of its name. */
export function PasswordField({ label, shown, show, children, ...input }: {
  label: string;
  shown: boolean;
  show: (shown: boolean) => void;
  /** What belongs below the field. */
  children?: ComponentChildren;
} & Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'label' | 'children'>) {
  return (
    <div class="password-field">
      <label>
        {label}
        <input {...({ ...input, type: shown ? 'text' : 'password' } as object)} required autoCapitalize="none" spellcheck={false} />
      </label>
      <button type="button" class="secondary" aria-label={shown ? t('auth.PasswordField.hide_password') : t('auth.PasswordField.show_password')} onClick={() => show(!shown)}>
        {shown ? t('auth.PasswordField.hide') : t('auth.PasswordField.show')}
      </button>
      {children}
    </div>
  );
}
