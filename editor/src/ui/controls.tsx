import { useLayoutEffect, useRef } from 'preact/hooks';
import type { ComponentChildren, JSX } from 'preact';
import { CROSS, Icon } from '../collections/Icon';
import { t } from '../words';

export type ButtonProps = JSX.IntrinsicElements['button'] & {
  variant?: 'primary' | 'secondary' | 'ghost' | 'danger';
};

export function Button({ variant = 'secondary', type = 'button', className = '', class: extra = className, ...props }: ButtonProps) {
  return <button {...props} type={type} class={`g-button g-button--${variant}${extra ? ` ${extra}` : ''}`} />;
}

/** The one cross that closes a window, a note or a panel. */
export function Close({ label, class: extra = '', ...props }: Omit<ButtonProps, 'label'> & { label: string }) {
  return <Button {...props} variant="ghost" class={`g-close${extra && ' ' + extra}`} aria-label={label}><Icon path={CROSS} /></Button>;
}

export type InputProps = JSX.IntrinsicElements['input'];
export function Input({ className = '', class: extra = className, ...props }: InputProps) {
  return <input {...props} class={`g-input${extra ? ` ${extra}` : ''}`} />;
}

export type SelectProps = JSX.IntrinsicElements['select'];
export function Select({ className = '', class: extra = className, children, ...props }: SelectProps & { children?: ComponentChildren }) {
  return <select {...props} class={`g-select${extra ? ` ${extra}` : ''}`}>{children}</select>;
}

export type DialogProps = {
  title: string;
  onDismiss: () => void;
  children: ComponentChildren;
  class?: string;
};

export function Dialog({ title, onDismiss, children, class: className = '' }: DialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = dialogRef.current!;
    const previous = document.activeElement;
    dialog.showModal();
    // A dialog that is a form starts in its first field, and not on the button that closes it.
    if (document.activeElement?.closest('.g-dialog__header')) dialog.querySelector<HTMLElement>('.g-dialog__body > form :is(input:not([type=checkbox], [type=radio]), textarea)')?.focus();
    return () => {
      dialog.close();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus({ preventScroll: true });
    };
  }, []);
  return <dialog ref={dialogRef} class={`g-dialog ${className}`} aria-label={title}
    onCancel={event => {
      // A file chooser inside that is closed without a file says so too.
      if (event.target !== event.currentTarget) return;
      event.preventDefault();
      onDismiss();
    }}
    onClose={() => {
      // Pressed twice, Escape closes the dialog without asking. Only the caller may close it.
      if (!dialogRef.current?.isConnected) return;
      dialogRef.current.showModal();
      onDismiss();
    }}>
    <div class="g-dialog__header">
      <h2 class="g-dialog__title">{title}</h2>
      <Close label={t('ui.controls.close_dialog')} onClick={onDismiss} />
    </div>
    <div class="g-dialog__body">{children}</div>
  </dialog>;
}

export type TableProps = { caption: string; children: ComponentChildren; class?: string };
export function Table({ caption, children, class: className = '' }: TableProps) {
  return <div class="g-table-wrap" role="region" aria-label={caption} tabIndex={0}>
    <table class={`g-table ${className}`}>
      <caption class="sr-only">{caption}</caption>
      {children}
    </table>
  </div>;
}
