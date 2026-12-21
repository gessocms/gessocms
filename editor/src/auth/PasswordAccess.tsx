import { useEffect, useState } from 'preact/hooks';

export type AccessProps = { back: () => void } & (
  | { mode: 'settings' }
  | { mode: 'login'; signedIn: () => Promise<void> }
  | {
      mode: 'setup';
      invite: string | null;
      setupTokenRequired: boolean;
      signedIn: () => Promise<void>;
    }
);

export function PasswordAccess(props: AccessProps) {
  const [Form, setForm] = useState<typeof import('./Password').Password | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const url = './password.js?v=3';
    void (import.meta.env.DEV ? import('./Password') : import(/* @vite-ignore */ url)).then(
      m => setForm(() => m.Password), () => setFailed(true),
    );
  }, []);
  if (Form) return <Form {...props} />;
  if (failed) return <><p role="alert">Couldn’t load password settings.</p><button onClick={props.back}>Back</button></>;
  return <p role="status">Loading…</p>;
}
