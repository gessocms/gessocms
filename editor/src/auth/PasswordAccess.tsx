import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { t } from '../words';

/**
 * `recover` runs on the sign-in page; `back` gets the name to sign in with, `refused` hears that the key was wrong.
 * `instead` is another way to use the link. It goes away with the link.
 */
export type AccessProps = { mode: 'settings'; back: () => void }
  | { mode: 'recover'; resetKey: string; instead?: ComponentChildren; back: (signInAs?: string) => void; refused: () => void };

export function PasswordAccess(props: AccessProps) {
  const [Form, setForm] = useState<typeof import('./Password').Password | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const url = './password.js?v=2';
    void (import.meta.env.DEV ? import('./Password') : import(/* @vite-ignore */ url)).then(
      m => setForm(() => m.Password), () => setFailed(true),
    );
  }, []);
  if (Form) return <Form {...props} />;
  if (failed) return <><p role="alert">{t('auth.PasswordAccess.couldnt_load_password_settings')}</p><button onClick={() => props.back()}>{t('auth.PasswordAccess.back')}</button></>;
  return <p role="status">{t('auth.PasswordAccess.loading')}</p>;
}
