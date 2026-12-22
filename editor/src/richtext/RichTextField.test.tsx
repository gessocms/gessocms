// @vitest-environment jsdom
import { render } from 'preact';
import { act } from 'preact/test-utils';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { unwrap, wrap } from './bare';
import { RichTextField } from './RichTextField';

const host = document.createElement('div');
document.body.append(host);
afterEach(() => act(() => render(null, host)));

describe('the text of a block on a page', () => {
  it('is one paragraph without its tag, or blocks as they are', () => {
    for (const [stored, edited] of [
      ['', ''],
      ['One <b>two</b><br>three', '<p>One <b>two</b><br>three</p>'],
      ['<p>One</p><p>Two</p>', '<p>One</p><p>Two</p>'],
      ['<ul><li><p>One</p></li></ul>', '<ul><li><p>One</p></li></ul>'],
    ]) {
      expect(wrap(stored)).toBe(edited);
      expect(unwrap(edited)).toBe(stored);
    }
  });

  it('opens in the writing editor without being changed', () => {
    const onChange = vi.fn();
    void act(() => render(<RichTextField label="Text" value="Fish &amp; <b>chips</b>" bare onChange={onChange} />, host));
    expect(host.querySelector('[role=textbox]')!.innerHTML).toContain('<p>Fish &amp; <strong>chips</strong></p>');
    expect(onChange).not.toHaveBeenCalled();
  });
});
