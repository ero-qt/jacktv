import { render } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import Noise from './Noise.svelte';

// runs before the imports because `svelte/motion` reads its query on import
const { reducedMotionQuery, darkModeQuery } = vi.hoisted(() => {
  const reducedMotionQuery = Object.assign(new EventTarget(), {
    matches: false,
  });
  const darkModeQuery = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal('matchMedia', (query: string) =>
    query.includes('prefers-reduced-motion')
      ? reducedMotionQuery
      : darkModeQuery,
  );

  return { reducedMotionQuery, darkModeQuery };
});

const getContext = vi.spyOn(HTMLCanvasElement.prototype, 'getContext');

beforeEach(() => {
  vi.useFakeTimers();
  getContext.mockReset().mockReturnValue(null);
});

afterEach(() => {
  vi.useRealTimers();
});

function showNoise({ reducedMotion }: { reducedMotion: boolean }) {
  reducedMotionQuery.matches = reducedMotion;

  return render(Noise, { class: '' });
}

describe('shown', () => {
  test('is hidden from screen readers', () => {
    const { container } = showNoise({ reducedMotion: false });

    const canvas = container.querySelector('canvas');
    expect(canvas?.getAttribute('aria-hidden')).toBe('true');
  });

  test('keeps asking for frames', () => {
    showNoise({ reducedMotion: false });

    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersToNextFrame();
    expect(vi.getTimerCount()).toBe(1);
  });

  test('reduced motion: draws 1 still picture', () => {
    showNoise({ reducedMotion: true });

    expect(getContext).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(0);
  });

  test('reduced motion: draws again when the color scheme changes', async () => {
    showNoise({ reducedMotion: true });
    darkModeQuery.dispatchEvent(new Event('change'));
    await tick();

    expect(getContext).toHaveBeenCalledTimes(2);
  });
});

describe('frozen', () => {
  test('stops drawing', async () => {
    const { rerender } = showNoise({ reducedMotion: false });
    vi.advanceTimersToNextFrame();
    getContext.mockClear();
    await rerender({ frozen: true });
    vi.advanceTimersByTime(1000);

    expect(getContext).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('removed', () => {
  test('cancels its frame', () => {
    const { unmount } = showNoise({ reducedMotion: false });
    vi.advanceTimersToNextFrame();
    unmount();

    expect(vi.getTimerCount()).toBe(0);
  });
});
