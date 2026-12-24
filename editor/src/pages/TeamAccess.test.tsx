// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { ResetLink, resetLink, withRole } from './TeamAccess';

afterEach(() => vi.unstubAllGlobals());


describe('team access', () => {
  it('keeps the reset key out of what the browser sends', () => {
    const url = new URL(resetLink('https://cms.example', 'secret-key'));
    expect(url.pathname + url.search).toBe('/editor/?reset');
    expect(url.hash).toBe('#secret-key');
  });

  it('changes one role and keeps the rest', () => {
    expect(withRole(['owner'], 'editor', true)).toEqual(['owner', 'editor']);
    expect(withRole(['owner', 'editor'], 'owner', false)).toEqual(['editor']);
    expect(withRole(['owner'], 'owner', true)).toEqual(['owner']);
  });

  it('says what a reset link is for while the provider is required', async () => {
    const status = { setupRequired: false, user: null, sso: { label: 'Corp', required: true } };
    vi.stubGlobal('fetch', async () => new Response(JSON.stringify(status)));
    // jsdom draws no dialogs.
    HTMLDialogElement.prototype.showModal ??= () => {};
    HTMLDialogElement.prototype.close ??= () => {};
    const host = document.body.appendChild(document.createElement('div'));
    await act(() => render(<ResetLink id="u" name="Ed" twoFactor={false} close={() => {}} />, host));
    await vi.waitFor(() => expect(document.body.textContent).toContain('lets Ed connect Corp to this account'));
    act(() => render(null, host));
    host.remove();
  });
});
