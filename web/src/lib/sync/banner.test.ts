// SPDX-License-Identifier: AGPL-3.0-or-later
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BannerTimer, MIN_SHOWN_MS, SHOW_AFTER_MS } from './banner';

describe('BannerTimer', () => {
  let shown: boolean;
  let changes: number;
  let b: BannerTimer;

  beforeEach(() => {
    vi.useFakeTimers();
    shown = false;
    changes = 0;
    b = new BannerTimer((s) => {
      shown = s;
      changes++;
    });
  });
  afterEach(() => vi.useRealTimers());

  it('does not show for a drop shorter than the show delay', () => {
    b.set(true);
    vi.advanceTimersByTime(SHOW_AFTER_MS - 1);
    b.set(false);
    vi.advanceTimersByTime(10_000);
    expect(changes).toBe(0);
  });

  it('shows once the stream stays down for the show delay', () => {
    b.set(true);
    vi.advanceTimersByTime(SHOW_AFTER_MS);
    expect(shown).toBe(true);
  });

  it('stays readable for the minimum time after the stream comes back', () => {
    b.set(true);
    vi.advanceTimersByTime(SHOW_AFTER_MS);
    vi.advanceTimersByTime(100);
    b.set(false);
    vi.advanceTimersByTime(MIN_SHOWN_MS - 101);
    expect(shown).toBe(true);
    vi.advanceTimersByTime(1);
    expect(shown).toBe(false);
  });

  it('hides at once when it has already been up long enough', () => {
    b.set(true);
    vi.advanceTimersByTime(SHOW_AFTER_MS + MIN_SHOWN_MS);
    b.set(false);
    vi.advanceTimersByTime(0);
    expect(shown).toBe(false);
  });

  it('stays up without a gap when the stream drops again while hiding', () => {
    b.set(true);
    vi.advanceTimersByTime(SHOW_AFTER_MS);
    b.set(false);
    vi.advanceTimersByTime(500);
    b.set(true);
    vi.advanceTimersByTime(10_000);
    expect(shown).toBe(true);
    expect(changes).toBe(1);
  });
});
