import { describe, expect, it } from 'vitest';
import { zoneName } from './zoneList';
import { toLocal, toUtc } from './zones';

describe('moments in a time zone', () => {
  it('goes there and back, in summer and winter', () => {
    expect(toUtc('2026-07-01T09:30', 'Europe/Berlin')).toBe('2026-07-01T07:30:00Z');
    expect(toUtc('2026-12-22T09:30', 'Europe/Berlin')).toBe('2026-12-22T08:30:00Z');
    expect(toUtc('2026-12-22T09:30', 'Asia/Kolkata')).toBe('2026-12-22T04:00:00Z');
    expect(toUtc('2026-12-31T23:30', 'America/Sao_Paulo')).toBe('2027-01-01T02:30:00Z');
    for (const zone of ['UTC', 'Europe/Berlin', 'Asia/Kolkata', 'America/Sao_Paulo', 'Pacific/Auckland']) {
      expect(toLocal(toUtc('2026-10-25T12:15', zone), zone)).toBe('2026-10-25T12:15');
    }
  });

  it('has an answer for the hours when clocks change', () => {
    // 02:30 does not exist on 29 March, and comes twice on 25 October.
    expect(toUtc('2026-03-29T02:30', 'Europe/Berlin')).toBe('2026-03-29T01:30:00Z');
    expect(toUtc('2026-10-25T02:30', 'Europe/Berlin')).toBe('2026-10-25T00:30:00Z');
    expect(toUtc('2026-03-08T02:30', 'America/New_York')).toBe('2026-03-08T07:30:00Z');
  });

  it('gives nothing for what is not a time', () => {
    expect(toUtc('', 'UTC')).toBe('');
    expect(toLocal('soon', 'UTC')).toBe('');
  });

  it('names a zone with its offset', () => {
    expect(zoneName('Asia/Kolkata', 0)).toBe('Asia/Kolkata (GMT+5:30)');
    expect(zoneName('America/New_York', Date.UTC(2026, 0, 1))).toBe('America/New York (GMT-5)');
    expect(zoneName('America/Sao_Paulo', Date.UTC(2026, 0, 1))).toBe('America/São Paulo (GMT-3)');
    expect(zoneName('UTC')).toBe('UTC (GMT)');
  });
});
