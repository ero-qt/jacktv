import { render } from '@testing-library/svelte';
import { expect, test } from 'vitest';

import Strip from './Strip.svelte';

test('strip: lights 1 bar per success', async () => {
  const { container, rerender } = render(Strip, { successes: 0 });
  const strip = container.querySelector('[aria-hidden]');

  for (let successes = 0; successes <= 7; successes++) {
    await rerender({ successes });

    expect(strip?.children.length).toBe(7);
    expect(container.querySelectorAll('[data-lit]').length).toBe(successes);
  }
});

test('strip: counts delay from first new bar', async () => {
  const { container, rerender } = render(Strip, { successes: 0 });

  for (const [successes, orders] of [
    [1, ['0']],
    [3, ['-1', '0', '1']],
    [4, ['-3', '-2', '-1', '0']],
  ] as const) {
    await rerender({ successes });

    const lit = container.querySelectorAll<HTMLElement>('[data-lit]');
    expect(
      Array.from(lit, (bar) => bar.style.getPropertyValue('--order')),
    ).toEqual(orders);
  }
});
