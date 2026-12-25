import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { LoadError, startAgain } from '../ui/loaded';
import { Skeleton } from '../ui/kit';
import { t } from '../words';

/**
 * `recover` runs on the sign-in page; `back` gets the name to sign in with, `refused` hears that the key was wrong.
 * `instead` is another way to use the link. It goes away with the link.
 * `byMail` is the address typed so far, where a link can come by mail.
 */
export type AccessProps = { mode: 'settings'; back: () => void }
  | { mode: 'recover'; resetKey: string; instead?: ComponentChildren; byMail?: string; back: (signInAs?: string) => void; refused: () => void };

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
  if (failed) return <LoadError retry={startAgain}>{t('auth.PasswordAccess.couldnt_load_password_settings')}</LoadError>;
  return <Skeleton label={t('auth.PasswordAccess.loading')} />;
}
