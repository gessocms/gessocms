import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { messageOf, RequestError } from '../api/request';
import { Button } from './controls';
import { t } from '../words';

/** What was asked for, or why it did not come. */
export interface Loaded<T> {
  value?: T;
  error: string;
  /** It is not there any more. Asking again does not help. */
  gone: boolean;
  /** Ask again. What is there stays until the answer comes. */
  reload: () => void;
  set: (value: T) => void;
}

/** Read something from the server when a screen opens, and again when `deps` change. */
export function useLoaded<T>(read: (signal: AbortSignal) => Promise<T>, deps: unknown[]): Loaded<T> {
  const [state, setState] = useState<{ key: string; value?: T; error: string; gone?: boolean }>({ key: '', error: '' });
  const [attempt, retry] = useState(0);
  const key = JSON.stringify(deps);
  useEffect(() => {
    const request = new AbortController();
    read(request.signal).then(
      (value) => request.signal.aborted || setState({ key, value, error: '' }),
      (cause) => request.signal.aborted || setState((old) => ({ key, value: old.key === key ? old.value : undefined, error: messageOf(cause), gone: cause instanceof RequestError && cause.status === 404 })),
    );
    return () => request.abort();
  }, [key, attempt]);
  const current = state.key === key;
  return {
    value: current ? state.value : undefined,
    error: current ? state.error : '',
    gone: current && !!state.gone,
    reload: () => retry((n) => n + 1),
    set: (value) => setState({ key, value, error: '' }),
  };
}

/** The one way to say that something went wrong. With `retry` there is something to do about it. */
export function Problem({ children, retry }: { children: ComponentChildren; retry?: () => void }) {
  return (
    <p class="load-problem" role="alert">
      <span>{children}</span>{retry && <> <Button onClick={retry}>{t('ui.loaded.try_again')}</Button></>}
    </p>
  );
}

/** What was asked for did not come. */
export function LoadError({ children, retry }: { children: string; retry: () => void }) {
  return <Problem retry={retry}>{children}</Problem>;
}

/** A part of the editor did not come. Only a fresh page asks for it again. */
export const startAgain = () => location.reload();

/** A screen of its own file, fetched the first time it is needed. */
export function useScreen<T>(load: () => Promise<T>): { screen?: T; failed: boolean } {
  const [screen, setScreen] = useState<{ value: T }>();
  const [failed, fail] = useState(false);
  useEffect(() => {
    let live = true;
    load().then(
      (value) => live && setScreen({ value }),
      () => live && fail(true),
    );
    return () => {
      live = false;
    };
  }, []);
  return { screen: screen?.value, failed };
}
