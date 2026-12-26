// @vitest-environment jsdom
import { render, type ComponentChildren } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { Dialog } from './controls';

const host = document.createElement('div');
const { showModal, close } = HTMLDialogElement.prototype;
beforeEach(() => {
  document.body.append(host);
  // As a browser does it: the first thing that can have the focus gets it.
  HTMLDialogElement.prototype.showModal = function (this: HTMLDialogElement) {
    this.open = true;
    (this.querySelector<HTMLElement>('[autofocus]') ?? this.querySelector<HTMLElement>('button, input, textarea, a[href]'))?.focus();
  };
  HTMLDialogElement.prototype.close = function (this: HTMLDialogElement) { this.open = false; };
});
afterEach(() => {
  render(null, host);
  Object.assign(HTMLDialogElement.prototype, { showModal, close });
});
const show = (children: ComponentChildren) => act(() => render(<Dialog title="New release" onDismiss={() => {}}>{children}</Dialog>, host));

it('starts in the first field of a form, so that typing and Enter do not close it', async () => {
  await show(<form><input type="radio" /><input name="name" /><button>Create</button></form>);
  expect(document.activeElement!.getAttribute('name')).toBe('name');
});

it('leaves the focus where it is when there is nothing to type', async () => {
  await show(<p>Read this.</p>);
  expect(document.activeElement!.closest('.g-dialog__header')).not.toBeNull();
});
