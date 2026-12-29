import { render } from '@testing-library/svelte';
import { expect, test } from 'vitest';

import Strip from './Strip.svelte';

test('strip: lights floor(7 * finished / 4) bars', async () => {
  const { container, rerender } = render(Strip, { finished: 0 });
  const strip = container.querySelector('[aria-hidden]');

  for (const [finished, lit] of [
    [0, 0],
    [1, 1],
    [2, 3],
    [3, 5],
    [4, 7],
  ]) {
    await rerender({ finished });

    expect(strip?.children.length).toBe(7);
    expect(container.querySelectorAll('[data-lit]').length).toBe(lit);
  }
});

test('strip: counts delay from first new bar', async () => {
  const { container, rerender } = render(Strip, { finished: 0 });

  for (const [finished, orders] of [
    [1, ['0']],
    [2, ['-1', '0', '1']],
    [3, ['-3', '-2', '-1', '0', '1']],
  ] as const) {
    await rerender({ finished });

    const lit = container.querySelectorAll<HTMLElement>('[data-lit]');
    expect(
      Array.from(lit, (bar) => bar.style.getPropertyValue('--order')),
    ).toEqual(orders);
  }
});
