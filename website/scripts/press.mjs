// Turns what was photographed into WebP, in a tab of the browser, so that no other program is needed for it.

/** `press(png, quality, widths)` gives one file for each of `widths(full width)`: `{ width, height, bytes }`. Without `widths` it keeps the size. */
export async function presser(browser) {
  const tab = await browser.newPage();
  return async (png, quality = 0.86, widths = (width) => [width]) => {
    // A PNG names its width there.
    const full = png.readUInt32BE(16);
    const files = await tab.evaluate(async ([data, quality, widths]) => {
      const picture = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
      const out = [];
      for (const width of widths) {
        const small = width === picture.width ? picture : await createImageBitmap(picture, { resizeWidth: width, resizeQuality: 'high' });
        const canvas = new OffscreenCanvas(small.width, small.height);
        canvas.getContext('2d').drawImage(small, 0, 0);
        const bytes = new Uint8Array(await (await canvas.convertToBlob({ type: 'image/webp', quality })).arrayBuffer());
        let text = '';
        for (let i = 0; i < bytes.length; i += 8192) text += String.fromCharCode(...bytes.subarray(i, i + 8192));
        out.push({ width: small.width, height: small.height, data: btoa(text) });
      }
      return out;
    }, [png.toString('base64'), quality, widths(full)]);
    return files.map(({ data, ...size }) => ({ ...size, bytes: Buffer.from(data, 'base64') }));
  };
}

/** The full size, and half of it for screens that show one dot for each. */
export const both = (width) => [width, Math.round(width / 2)];
