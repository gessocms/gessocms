import { expect, it } from 'vitest';
import { refusal } from './uploads';

it('refuses a file before sending it when the server would', () => {
  const limits = { image: 10, document: 20, audio: 30, video: 30 };
  const made = (name: string, type: string, size: number) => new File([new Uint8Array(size)], name, { type });
  expect(refusal(made('a.png', 'image/png', 10), limits)).toBe('');
  expect(refusal(made('a.png', 'image/png', 11), limits)).toMatch(/limit/);
  expect(refusal(made('a.pdf', 'application/pdf', 11), limits)).toBe('');
  expect(refusal(made('a.pdf', 'application/pdf', 0), limits)).toMatch(/empty/);
  expect(refusal(made('a.exe', 'application/x-msdownload', 5), limits)).toMatch(/does not take/);
});
