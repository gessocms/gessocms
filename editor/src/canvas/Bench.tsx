/** Below the page while somebody builds: where the chosen block is, how wide the page is and how large it shows. */
import { useEffect, useRef, useState } from 'preact/hooks';
import { isMac, keysText } from '../actions/keys';
import { calledIn, placeOf } from '../layers/acts';
import { canvasWidth, DEVICES, type DeviceId } from '../state/device';
import type { GessoHost } from '../state';
import './bench.css';
import { t } from '../words';

const [LEAST, MOST] = [320, 2560];
const host = (): GessoHost => globalThis.__gesso!;

/** A width belongs to the device whose styles a browser of that width takes. */
export function deviceOf(width: number): DeviceId {
  return width <= 480 ? 'mobile' : width <= 768 ? 'tablet' : 'desktop';
}

function widen(width: number): void {
  const { store } = host();
  const next = Math.min(Math.max(Math.round(width), LEAST), MOST);
  const device = deviceOf(next);
  if (store.getState().device !== device) store.setDevice(device);
  store.set({ wide: next === canvasWidth(device) ? null : next, fitted: false });
}

const press = (keys: string) => host().act?.({ what: 'key', keys });

export function Bench() {
  const { useDoc, store } = host();
  const root = useDoc((s) => s.page?.root);
  const selection = useDoc((s) => s.selection);
  const also = useDoc((s) => s.also);
  const device = useDoc((s) => s.device);
  const wide = useDoc((s) => s.wide);
  const zoom = useDoc((s) => s.zoom);
  const scale = useDoc((s) => s.scale ?? 1);
  const rulers = useDoc((s) => !!s.rulers);
  const width = wide || canvasWidth(device);
  const at = root && placeOf(root, selection);
  const path = at ? [...at.around.slice(1), at.node].map((node) => ({ id: node.id, name: calledIn(placeOf(root, node.id)!) })) : [];
  const key = (keys: string) => ` (${keysText(keys, isMac())})`;
  return (
    <div class="bench" role="group" aria-label={t('canvas.Bench.view_of_the_page')}>
      <nav aria-label={t('canvas.Bench.where_the_block_is')}>
        <ol>
          <li><button type="button" aria-current={at ? undefined : 'true'} onClick={() => store.select(null)}>{t('canvas.Bench.page')}</button></li>
          {path.map(({ id, name }) => (
            <li key={id}><button type="button" aria-current={id === selection ? 'true' : undefined} onClick={() => store.select(id)}>{name}</button></li>
          ))}
          {!!also?.length && <li>{t('canvas.Bench.and_more', { count: also.length })}</li>}
        </ol>
      </nav>
      <div class="bench-tools">
        <Width width={width} />
        <hr />
        <button type="button" aria-label={t('canvas.Bench.smaller')} title={t('canvas.Bench.smaller') + key('-')} onClick={() => press('-')}>−</button>
        <button type="button" class="bench-size" title={t('canvas.Bench.show_it_in_its_real') + key('1')} aria-label={t('canvas.Bench.shown_at_show_it_in', { percent: Math.round(scale * 100) })} onClick={() => press('1')}>{Math.round(scale * 100)}%</button>
        <button type="button" aria-label={t('canvas.Bench.larger')} title={t('canvas.Bench.larger') + key('+')} onClick={() => press('+')}>+</button>
        <button type="button" aria-pressed={!zoom} title={t('canvas.Bench.show_its_whole_width') + key('0')} onClick={() => press('0')}>{t('canvas.Bench.fit')}</button>
        <hr />
        <button type="button" aria-pressed={rulers} onClick={() => store.set({ rulers: !rulers })}>{t('canvas.Bench.rulers')}</button>
        <button type="button" title={t('canvas.Bench.search_and_commands') + key('mod+k')} onClick={() => press('mod+k')}>{t('canvas.Bench.commands')}</button>
        <button type="button" aria-label={t('canvas.Bench.keys')} title={t('canvas.Bench.keys') + key('?')} onClick={() => press('?')}>?</button>
      </div>
      <Edge width={width} scale={scale} />
    </div>
  );
}

function Width({ width }: { width: number }) {
  const [draft, type] = useState<string | null>(null);
  const settle = () => {
    const n = Number(draft);
    if (draft !== null && n) widen(n);
    type(null);
  };
  return (
    <label>
      {t('canvas.Bench.width')}
      <input inputMode="numeric" aria-label={t('canvas.Bench.width_of_the_page_in')} value={draft ?? width} maxLength={4}
        onInput={(e) => type(e.currentTarget.value.replace(/\D/g, ''))}
        onBlur={settle}
        onKeyDown={(e) => {
          if (e.key === 'Enter') return settle();
          const dir = { ArrowUp: 1, ArrowDown: -1 }[e.key];
          if (!dir) return;
          e.preventDefault();
          type(null);
          widen(width + dir * (e.shiftKey ? 100 : 10));
        }} />
    </label>
  );
}

/** The right edge of the page, to drag it wider or narrower. */
function Edge({ width, scale }: { width: number; scale: number }) {
  const el = useRef<HTMLDivElement>(null);
  const from = useRef({ x: 0, width: 0, scale: 1 });
  const { setDevice } = host().store;
  // Beside the page, which is in the middle of its place.
  useEffect(() => {
    const slot = el.current!.closest('.canvas')!.querySelector<HTMLElement>('.slot-canvas')!;
    const fit = slot.querySelector<HTMLElement>('.canvas-fit')!;
    const put = () => {
      const [a, b] = [slot.parentElement!.getBoundingClientRect(), fit.getBoundingClientRect()];
      el.current?.style.setProperty('left', Math.min(b.right - a.left + 4, a.width - 22) + 'px');
    };
    put();
    const watch = new ResizeObserver(put);
    watch.observe(slot);
    watch.observe(fit);
    return () => watch.disconnect();
  }, []);
  const name = DEVICES.find(({ id }) => id === deviceOf(width))!.label;
  return (
    <div ref={el} class="canvas-edge" role="slider" tabIndex={0} aria-label={t('canvas.Bench.width_of_the_page')} title={t('canvas.Bench.drag_to_change_the_width')}
      aria-valuemin={LEAST} aria-valuemax={MOST} aria-valuenow={width} aria-valuetext={t('canvas.Bench.pixels', { width, device: name })}
      onPointerDown={(e) => {
        if (e.button) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        from.current = { x: e.clientX, width, scale };
      }}
      onPointerMove={(e) => {
        // Both sides move, because the page stays in the middle.
        if (e.currentTarget.hasPointerCapture(e.pointerId)) widen(from.current.width + (2 * (e.clientX - from.current.x)) / from.current.scale);
      }}
      onDblClick={() => setDevice(deviceOf(width))}
      onKeyDown={(e) => {
        const dir = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[e.key];
        if (e.key === 'Home') widen(LEAST);
        else if (e.key === 'End') widen(MOST);
        else if (dir) widen(width + dir * (e.shiftKey ? 100 : 10));
        else return;
        e.preventDefault();
      }} />
  );
}
