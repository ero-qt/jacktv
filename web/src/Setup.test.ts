import { render, screen } from '@testing-library/svelte';
import { describe, expect, test, vi } from 'vitest';

import Setup from './Setup.svelte';

function answerWith(body: object | null, status = 200) {
  vi.stubGlobal('fetch', async () => Response.json(body, { status }));
}

describe('setup page', () => {
  test('any stage: only loads /api/state', async () => {
    const fetch = vi.fn(async () => Response.json({ stage: 'awaiting_owner' }));
    vi.stubGlobal('fetch', fetch);
    render(Setup);
    await screen.findByText('No password yet');

    expect(fetch.mock.calls).toEqual([['/api/state']]);
  });

  test('awaiting_code: says to run the install script', async () => {
    answerWith({ stage: 'awaiting_code' });
    render(Setup);

    expect(
      await screen.findByText(
        'No setup code on this server. Run the install script again.',
      ),
    ).toBeTruthy();
  });

  test('awaiting_owner: says there is no password', async () => {
    answerWith({ stage: 'awaiting_owner' });
    render(Setup);

    expect(await screen.findByText('No password yet')).toBeTruthy();
  });

  test('error 500: says to reload', async () => {
    answerWith(null, 500);
    render(Setup);

    expect(
      await screen.findByText('Can’t load the setup state. Reload the page.'),
    ).toBeTruthy();
  });

  test('server gone: says to reload', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('Failed to fetch');
    });
    render(Setup);

    expect(
      await screen.findByText('Can’t load the setup state. Reload the page.'),
    ).toBeTruthy();
  });

  test('answer is not JSON: says to reload', async () => {
    vi.stubGlobal('fetch', async () => new Response('<!doctype html>'));
    render(Setup);

    expect(
      await screen.findByText('Can’t load the setup state. Reload the page.'),
    ).toBeTruthy();
  });

  test('slow server: shows no message until the answer arrives', async () => {
    const { promise, resolve } = Promise.withResolvers<Response>();
    vi.stubGlobal('fetch', () => promise);
    const { container } = render(Setup);

    expect(container.querySelector('p')?.textContent.trim()).toBe('');

    resolve(Response.json({ stage: 'awaiting_owner' }));

    expect(await screen.findByText('No password yet')).toBeTruthy();
  });
});
