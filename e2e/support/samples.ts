// Small files of each kind, made here, and a way to put them in the media library.
import type { Page } from 'playwright-core';

export interface Payload {
  name: string;
  mimeType: string;
  buffer: Buffer;
}
export const payload = (name: string, mimeType: string, data: string | Buffer): Payload => ({
  name,
  mimeType,
  buffer: Buffer.isBuffer(data) ? data : Buffer.from(data, 'latin1'),
});

/** One page that says `text`. `after` goes behind the end of the file. */
export function pdf(text: string, extra = '', after = ''): string {
  const draw = `BT /F1 24 Tf 40 90 Td (${text}) Tj ET`;
  const parts = [
    `<< /Type /Catalog /Pages 2 0 R ${extra} >>`,
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
    `<< /Length ${draw.length} >>\nstream\n${draw}\nendstream`,
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
  ];
  let out = '%PDF-1.4\n';
  const at = parts.map((part, i) => {
    const start = out.length;
    out += `${i + 1} 0 obj\n${part}\nendobj\n`;
    return start;
  });
  const table = out.length;
  out += `xref\n0 6\n0000000000 65535 f \n${at.map((n) => `${String(n).padStart(10, '0')} 00000 n \n`).join('')}`;
  return `${out}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${table}\n%%EOF\n${after}`;
}

/** Half a second of a tone. */
export function wav(): Buffer {
  const rate = 8000;
  const out = Buffer.alloc(44 + rate);
  out.write('RIFF', 0, 'latin1');
  out.writeUInt32LE(36 + rate, 4);
  out.write('WAVEfmt ', 8, 'latin1');
  for (const [value, at, size] of [[16, 16, 4], [1, 20, 2], [1, 22, 2], [rate, 24, 4], [rate * 2, 28, 4], [2, 32, 2], [16, 34, 2]] as const) {
    if (size === 4) out.writeUInt32LE(value, at);
    else out.writeUInt16LE(value, at);
  }
  out.write('data', 36, 'latin1');
  out.writeUInt32LE(rate, 40);
  for (let i = 0; i < rate / 2; i++) out.writeInt16LE(Math.round(8000 * Math.sin(i / 3)), 44 + i * 2);
  return out;
}

/** A second of video, recorded by the browser itself. */
export async function webm(page: Page): Promise<Buffer> {
  const bytes = await page.evaluate(async () => {
    const canvas = document.createElement('canvas');
    canvas.width = 320;
    canvas.height = 180;
    const draw = canvas.getContext('2d')!;
    const recorder = new MediaRecorder(canvas.captureStream(15), { mimeType: 'video/webm;codecs=vp8' });
    const parts: Blob[] = [];
    recorder.ondataavailable = (event) => parts.push(event.data);
    const stopped = new Promise((done) => (recorder.onstop = done));
    recorder.start();
    for (let i = 0; i < 15; i++) {
      draw.fillStyle = `hsl(${i * 20} 60% 50%)`;
      draw.fillRect(0, 0, 320, 180);
      await new Promise((done) => setTimeout(done, 66));
    }
    recorder.stop();
    await stopped;
    return [...new Uint8Array(await new Blob(parts).arrayBuffer())];
  });
  return Buffer.from(bytes);
}

export const VTT = 'WEBVTT\n\n00:00.000 --> 00:01.000\nWelcome to the workshop\n';

export const send = (page: Page, file: Payload) =>
  page.evaluate(
    async ([name, type, data]) => {
      const form = new FormData();
      form.append('file', new File([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], name, { type }));
      const csrf = /gesso_csrf=([^;]+)/.exec(document.cookie)?.[1] ?? '';
      const res = await fetch('/api/editor/media', { method: 'POST', headers: { 'x-csrf-token': csrf }, body: form });
      const body = await res.json().catch(() => null);
      return { status: res.status, src: res.ok ? String(body.src) : '' };
    },
    [file.name, file.mimeType, file.buffer.toString('base64')] as const,
  );
