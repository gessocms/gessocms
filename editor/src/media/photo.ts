import { t } from '../words';

// Photos that phones save as HEIC, and AVIF. Not every browser of a visitor shows
// them, so the library takes none. A browser that can read one makes a JPEG of it.

const TYPES: Record<string, string> = { 'image/heic': 'HEIC', 'image/heif': 'HEIC', 'image/avif': 'AVIF' };
const NAMES = /\.(heic|heif|hif|avif)$/i;

/** HEIC or AVIF, by the type, and by the name where the system knows no type. */
export function photoFormat({ name, type }: { name: string; type: string }): string | null {
  const ending = NAMES.exec(name)?.[1];
  return TYPES[type] ?? (!type && ending ? (/avif/i.test(ending) ? 'AVIF' : 'HEIC') : null);
}

/** An iPhone hands over a JPEG by itself, but only where nobody asks for HEIC. */
const givesJpeg = ({ userAgent, maxTouchPoints }: Navigator) =>
  /iPhone|iPad|iPod/.test(userAgent) || (/Macintosh/.test(userAgent) && maxTouchPoints > 1);
export const alsoAccepts = (by: Navigator = navigator) => (givesJpeg(by) ? '' : ',image/heic,.heic,.heif,image/avif,.avif');

/** As many pixels as a photo of 12 megapixels. Safari on a phone draws no more than 16. */
const MOST = 4032 * 3024;

/** The size to draw a photo of this size in. */
export function drawnSize(width: number, height: number): [number, number] {
  const part = Math.min(1, Math.sqrt(MOST / (width * height)));
  return [Math.max(1, Math.round(width * part)), Math.max(1, Math.round(height * part))];
}

/** A JPEG of a photo that the library does not take. Says what to do when this browser cannot make one. */
export async function jpegOf(file: File): Promise<File> {
  const format = photoFormat(file) ?? 'HEIC';
  // It comes turned the way the camera was held.
  const photo = await createImageBitmap(file).catch(() => null);
  if (!photo) throw new Error(t('media.photo.this_browser_cannot_read_photos', { format }));
  const canvas = document.createElement('canvas');
  [canvas.width, canvas.height] = drawnSize(photo.width, photo.height);
  const paper = canvas.getContext('2d');
  if (paper) {
    // A JPEG cannot be seen through.
    paper.fillStyle = '#fff';
    paper.fillRect(0, 0, canvas.width, canvas.height);
    paper.imageSmoothingQuality = 'high';
    paper.drawImage(photo, 0, 0, canvas.width, canvas.height);
  }
  photo.close();
  const jpeg = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/jpeg', 0.9));
  // Gives the memory back now, not when somebody tidies up.
  canvas.width = canvas.height = 0;
  if (!jpeg) throw new Error(t('media.photo.this_browser_could_not_turn'));
  return new File([jpeg], file.name.replace(NAMES, '') + '.jpg', { type: 'image/jpeg' });
}
