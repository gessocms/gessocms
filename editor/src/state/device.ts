import { t } from '../words';

export const DEVICES = [
  { id: 'desktop', label: t('state.device.desktop'), w: 1280, d: 'M2 3h12v8H2zM6 14h4M8 11v3' },
  { id: 'tablet', label: t('state.device.tablet'), w: 768, d: 'M4 1.5h8v13H4zM7.5 12.5h1' },
  { id: 'mobile', label: t('state.device.mobile'), w: 375, d: 'M5 1.5h6v13H5zM7.5 12.5h1' },
] as const;

export type DeviceId = (typeof DEVICES)[number]['id'];

export function canvasWidth(id: DeviceId): number {
  return DEVICES.find((d) => d.id === id)?.w ?? DEVICES[0].w;
}
