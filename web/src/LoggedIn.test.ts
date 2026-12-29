import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import LoggedIn from './LoggedIn.svelte';

const fetch = vi.fn<typeof globalThis.fetch>();
const onloggedout = vi.fn();
const onfailed = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('fetch', fetch);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function pressButton() {
  render(LoggedIn, { name: 'ada', onloggedout, onfailed });

  return fireEvent.click(screen.getByRole('button', { name: 'Log out' }));
}

describe('button pressed', () => {
  test('posts to /api/logout', async () => {
    fetch.mockResolvedValueOnce(new Response(null, { status: 204 }));
    await pressButton();

    await waitFor(() => expect(onloggedout).toHaveBeenCalledOnce());
    expect(fetch.mock.calls).toEqual([['/api/logout', { method: 'POST' }]]);
  });

  test('twice: posts once', async () => {
    fetch.mockReturnValue(new Promise(() => {}));
    await pressButton();
    // uses `click` because `fireEvent` also reaches disabled buttons
    screen.getByRole('button').click();

    expect(fetch).toHaveBeenCalledOnce();
  });

  test('error 500: reports Server error', async () => {
    fetch.mockResolvedValueOnce(new Response(null, { status: 500 }));
    await pressButton();

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server error',
        detail: 'POST /api/logout returned 500',
      }),
    );
    expect(onloggedout).not.toHaveBeenCalled();
  });
});
