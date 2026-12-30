import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import Report from './Report.svelte';

const fetch = vi.fn<typeof globalThis.fetch>();
const onloggedout = vi.fn();
const onfailed = vi.fn();
const onoutdated = vi.fn();

const report = 'jacktv 0.0.0\n\nfailed step: start_jackui\n';

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('fetch', fetch);
  // jsdom doesn't have the methods of dialogs
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'clipboard');
  Reflect.deleteProperty(document, 'execCommand');
});

function press(name: string) {
  return fireEvent.click(screen.getByRole('button', { name }));
}

function renderReport() {
  return render(Report, { onloggedout, onfailed, onoutdated });
}

async function openReport() {
  const { component } = renderReport();
  fetch.mockResolvedValueOnce(new Response(report));
  await component.show();

  return screen.findByRole<HTMLTextAreaElement>('textbox', { name: 'Report' });
}

function setClipboard(writeText: () => Promise<void>) {
  const clipboard = { writeText: vi.fn(writeText) };
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: clipboard,
  });
  return clipboard;
}

describe('show', () => {
  test('shows text in dialog', async () => {
    const textBox = await openReport();

    expect(textBox.value).toBe(report);
    expect(textBox.readOnly).toBe(true);
    expect(screen.getByRole('dialog', { name: 'Report' })).toBeTruthy();
    expect(fetch.mock.calls).toEqual([['/api/vpn/report', { method: 'GET' }]]);
  });

  test('starts at first line', async () => {
    const textBox = await openReport();

    expect(textBox.selectionEnd).toBe(0);
  });

  test('twice: requests once', async () => {
    const { component } = renderReport();
    fetch.mockReturnValue(new Promise(() => {}));
    component.show();
    component.show();

    expect(fetch).toHaveBeenCalledOnce();
  });

  test('Close pressed: closes dialog', async () => {
    await openReport();
    await press('Close');

    expect(screen.queryByRole('dialog')).toBeNull();
  });

  test.each([
    [401, onloggedout],
    [404, onoutdated],
  ])('error %i: reports it', async (status, listener) => {
    const { component } = renderReport();
    fetch.mockResolvedValueOnce(new Response(null, { status }));
    await component.show();

    await waitFor(() => expect(listener).toHaveBeenCalledOnce());
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  test.each([200, 500])(
    'broken answer %i: reports Server error',
    async (status) => {
      const { component } = renderReport();
      const body = new ReadableStream({
        start: (controller) => controller.error(new TypeError('network error')),
      });
      fetch.mockResolvedValueOnce(new Response(body, { status }));
      await component.show();

      await waitFor(() =>
        expect(onfailed.mock.lastCall?.[0]).toMatchObject({
          title: 'Server error',
          detail: `GET /api/vpn/report returned ${status}`,
        }),
      );
    },
  );

  test.each([200, 401, 404, 500])(
    'page gone before answer %i: reports nothing',
    async (status) => {
      const { component, unmount } = renderReport();
      const { promise, resolve } = Promise.withResolvers<Response>();
      fetch.mockReturnValueOnce(promise);
      component.show();

      unmount();
      resolve(new Response(null, { status }));
      await new Promise((done) => setTimeout(done));

      for (const listener of [onloggedout, onfailed, onoutdated]) {
        expect(listener).not.toHaveBeenCalled();
      }
    },
  );
});

test('opens: focuses the text', async () => {
  const textBox = await openReport();

  expect(document.activeElement).toBe(textBox);
});

describe('Copy pressed', () => {
  test('with clipboard: copies text', async () => {
    const clipboard = setClipboard(() => Promise.resolve());
    await openReport();
    await press('Copy');

    expect(await screen.findByText('Copied')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Copy' })).toBeTruthy();
    expect(clipboard.writeText).toHaveBeenCalledExactlyOnceWith(report);
    expect(screen.getByRole('status').textContent.trim()).toBe('Copied');
  });

  test.each([
    ['clipboard missing', false],
    ['clipboard refused', true],
  ])('%s: uses old command', async (_, refused) => {
    if (refused) {
      setClipboard(() => Promise.reject(new Error()));
    }
    const textBox = await openReport();
    let selection = '';
    document.execCommand = vi.fn(() => {
      selection = textBox.value.slice(
        textBox.selectionStart,
        textBox.selectionEnd,
      );
      return true;
    });
    await press('Copy');

    expect(await screen.findByText('Copied')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Copy' })).toBeTruthy();
    expect(document.execCommand).toHaveBeenCalledExactlyOnceWith('copy');
    expect(selection).toBe(report);
  });

  test('nothing copies: leaves text selected', async () => {
    const textBox = await openReport();
    await press('Copy');

    await waitFor(() => expect(textBox.selectionEnd).toBe(report.length));
    expect(textBox.selectionStart).toBe(0);
    expect(screen.getByRole('button', { name: 'Copy' })).toBeTruthy();
  });
});
