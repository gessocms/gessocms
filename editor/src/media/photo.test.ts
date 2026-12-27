import { afterEach, expect, it, vi } from 'vitest';
import { accepts, kindOfFile } from './formats';
import { alsoAccepts, drawnSize, jpegOf, photoFormat } from './photo';
import { refusal } from './uploads';

afterEach(() => vi.unstubAllGlobals());
const made = (name: string, type: string, size = 5) => new File([new Uint8Array(size)], name, { type });

it('knows a photo that has to become a JPEG', () => {
  expect(photoFormat(made('a.bin', 'image/heic'))).toBe('HEIC');
  expect(photoFormat(made('IMG_1.HEIC', ''))).toBe('HEIC');
  expect(photoFormat(made('a.avif', 'image/avif'))).toBe('AVIF');
  expect(photoFormat(made('a.heic', 'image/jpeg'))).toBeNull();
  expect(kindOfFile(made('IMG_1.HEIC', ''))).toBe('image');
  // What is sent has another size.
  expect(refusal(made('IMG_1.HEIC', '', 50), { image: 10, document: 10, audio: 10, video: 10 })).toBe('');
});

it('can be chosen, but an iPhone still hands over a JPEG by itself', () => {
  const by = (userAgent: string, maxTouchPoints: number) => ({ userAgent, maxTouchPoints }) as Navigator;
  expect(alsoAccepts(by('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)', 5))).toBe('');
  expect(alsoAccepts(by('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 5))).toBe('');
  expect(alsoAccepts(by('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 0))).toContain('.heic');
  expect(accepts('image')).toContain('image/heic');
  expect(accepts('video')).not.toContain('heic');
});

it('draws a large photo in the size of 12 megapixels, and never larger than it is', () => {
  expect(drawnSize(8064, 6048)).toEqual([4032, 3024]);
  expect(drawnSize(4284, 5712)).toEqual([3024, 4032]);
  expect(drawnSize(640, 480)).toEqual([640, 480]);
});

it('says what to do when the browser cannot read it', async () => {
  vi.stubGlobal('createImageBitmap', () => Promise.reject(new DOMException('no', 'InvalidStateError')));
  await expect(jpegOf(made('a.heic', 'image/heic'))).rejects.toThrow(/cannot read HEIC photos. Save the photo as JPEG/);
});
