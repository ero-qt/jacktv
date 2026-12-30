import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import VpnForm from './VpnForm.svelte';

const fetch = vi.fn<typeof globalThis.fetch>();
const onsaved = vi.fn();
const onloggedout = vi.fn();
const onfailed = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('fetch', fetch);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const file = new File(['\ufeff[Interface]\r\n'], 'wg.conf');

function answerWith(status: number, body: object | null = null) {
  fetch.mockResolvedValueOnce(
    new Response(body && JSON.stringify(body), { status }),
  );
}

function showForm() {
  const { unmount } = render(VpnForm, { onsaved, onloggedout, onfailed });
  const input = document.querySelector<HTMLInputElement>('input')!;

  return { input, box: input.closest('label')!, unmount };
}

function choose(input: HTMLInputElement, chosen = file) {
  return fireEvent.change(input, { target: { files: [chosen] } });
}

function drop(target: Element, files: File[]) {
  return fireEvent.drop(target, { dataTransfer: { files } });
}

async function expectError(input: HTMLInputElement, text: string) {
  const error = (await screen.findByText(text)).closest('[id]');

  await waitFor(() => expect(document.activeElement).toBe(input));
  expect(input.disabled).toBe(false);
  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(input.getAttribute('aria-describedby')?.split(' ')).toContain(
    error?.id,
  );
}

describe('no file chosen', () => {
  test('shows box and hint', () => {
    const { input, box } = showForm();

    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
    expect(screen.getByLabelText('Drop or choose a WireGuard file')).toBe(
      input,
    );
    expect(input.type).toBe('file');
    expect(input.hasAttribute('accept')).toBe(false);
    expect(input.hasAttribute('aria-invalid')).toBe(false);
    const hint = screen.getByText(
      'Create a separate file for this server at your VPN provider.',
    );
    expect(input.getAttribute('aria-describedby')).toBe(hint.id);
    expect(box.querySelector('canvas')).toBeNull();
  });
});

describe('file chosen', () => {
  test('puts unchanged bytes to /api/vpn/file', async () => {
    const { input } = showForm();
    answerWith(204);
    await choose(input);

    await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
    expect(fetch.mock.calls).toEqual([
      [
        '/api/vpn/file',
        {
          method: 'PUT',
          headers: { 'Content-Type': 'text/plain' },
          body: await file.arrayBuffer(),
        },
      ],
    ]);
  });

  test('save running: shows file name, Saving and noise', async () => {
    const { input, box } = showForm();
    fetch.mockReturnValue(new Promise(() => {}));
    await choose(input);
    await waitFor(() => expect(fetch).toHaveBeenCalledOnce());

    expect(screen.getByText('wg.conf')).toBeTruthy();
    expect(screen.getByText('Saving')).toBeTruthy();
    expect(screen.queryByText('Drop or choose a WireGuard file')).toBeNull();
    expect(input.disabled).toBe(true);
    expect(box.querySelector('canvas')).toBeTruthy();

    await drop(box, [file]);

    expect(fetch).toHaveBeenCalledOnce();
  });

  test.each([
    [['PrivateKey']],
    [['PrivateKey', 'Address', 'PublicKey', 'Endpoint']],
  ])('%j missing: lists them', async (missing) => {
    const { input } = showForm();
    answerWith(422, { missing });
    await choose(input);

    await expectError(input, 'Missing in the file:');
    const items = screen.getAllByRole('listitem');
    expect(items.map((item) => item.textContent)).toEqual(missing);
    expect(onsaved).not.toHaveBeenCalled();
  });

  test('same file after an error: puts it again', async () => {
    const { input } = showForm();
    const clear = vi.spyOn(input, 'value', 'set');
    answerWith(422, { missing: ['Address'] });
    await choose(input);
    await expectError(input, 'Missing in the file:');

    // browsers only fire `change` for the same file if the input was cleared
    expect(clear).toHaveBeenCalledWith('');

    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await choose(input);

    expect(screen.queryByText('Missing in the file:')).toBeNull();
    resolve(new Response(null, { status: 204 }));
    await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
  });

  test('too large: shows error without noise', async () => {
    const { input, box } = showForm();
    answerWith(413);
    await choose(input);

    await expectError(input, 'The file is too large');
    expect(box.querySelector('canvas')).toBeNull();
    expect(onfailed).not.toHaveBeenCalled();
  });

  test('unreadable: shows error', async () => {
    const { input } = showForm();
    const unreadable = new File([], 'wg.conf');
    unreadable.arrayBuffer = () => Promise.reject(new Error());
    await choose(input, unreadable);

    await expectError(input, 'Can’t read the file');
    expect(fetch).not.toHaveBeenCalled();
  });

  test('session ended: reports it', async () => {
    const { input } = showForm();
    answerWith(401);
    await choose(input);

    await waitFor(() => expect(onloggedout).toHaveBeenCalledOnce());
    expect(onfailed).not.toHaveBeenCalled();
  });

  test.each([
    [500, null],
    [422, null],
    [422, {}],
    [422, { missing: [] }],
    [422, { missing: ['Other'] }],
  ])('error %i with %j: reports Server error', async (status, body) => {
    const { input } = showForm();
    answerWith(status, body);
    await choose(input);

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server error',
        detail: `PUT /api/vpn/file returned ${status}`,
      }),
    );
  });

  test('server gone: reports Server unreachable', async () => {
    const { input } = showForm();
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await choose(input);

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server unreachable',
        detail: 'PUT /api/vpn/file got no answer',
      }),
    );
  });

  test.each([204, 401, 500])(
    'form gone before answer %i: reports nothing',
    async (status) => {
      const { input, unmount } = showForm();
      const { promise, resolve } = Promise.withResolvers<Response>();
      fetch.mockReturnValueOnce(promise);
      await choose(input);
      await waitFor(() => expect(fetch).toHaveBeenCalledOnce());

      unmount();
      resolve(new Response(null, { status }));
      await new Promise((done) => setTimeout(done));

      for (const report of [onsaved, onloggedout, onfailed]) {
        expect(report).not.toHaveBeenCalled();
      }
    },
  );
});

describe('file still being read', () => {
  function slowFile() {
    const { promise, resolve } = Promise.withResolvers<ArrayBuffer>();
    const slow = new File([], 'slow.conf');
    slow.arrayBuffer = () => promise;

    return { slow, finish: () => resolve(new ArrayBuffer(1)) };
  }

  test('second file: puts only the first', async () => {
    const { input, box } = showForm();
    const { slow, finish } = slowFile();
    answerWith(204);
    const chosen = choose(input, slow);
    const dropped = drop(box, [file]);
    const droppedTwo = drop(box, [file, file]);
    await Promise.all([chosen, dropped, droppedTwo]);

    expect(screen.getByText('slow.conf')).toBeTruthy();
    finish();
    await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
    expect(fetch).toHaveBeenCalledOnce();
    expect(fetch.mock.lastCall?.[1]?.body).toHaveProperty('byteLength', 1);
  });

  test('form gone: puts nothing', async () => {
    const { input, unmount } = showForm();
    const { slow, finish } = slowFile();
    answerWith(204);
    await choose(input, slow);

    unmount();
    finish();
    await new Promise((done) => setTimeout(done));

    expect(fetch).not.toHaveBeenCalled();
  });
});

describe('file dropped', () => {
  test('on box: puts it', async () => {
    const { box } = showForm();
    answerWith(204);
    await drop(box, [file]);

    await waitFor(() => expect(onsaved).toHaveBeenCalledOnce());
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('2 files: shows Drop 1 file', async () => {
    const { input, box } = showForm();
    await drop(box, [file, file]);

    await expectError(input, 'Drop 1 file');
    expect(fetch).not.toHaveBeenCalled();
  });

  test('2 files after an error: replaces error', async () => {
    const { input, box } = showForm();
    answerWith(422, { missing: ['Address'] });
    await drop(box, [file]);
    await expectError(input, 'Missing in the file:');

    await drop(box, [file, file]);

    await expectError(input, 'Drop 1 file');
    expect(screen.queryByText('Missing in the file:')).toBeNull();
  });

  test('during a drag: unmarks box', async () => {
    const { box } = showForm();
    await fireEvent.dragOver(box);
    await drop(box, []);

    expect(box.hasAttribute('data-dragging')).toBe(false);
  });

  test('text: changes nothing', async () => {
    const { input, box } = showForm();
    await drop(box, []);

    expect(input.hasAttribute('aria-invalid')).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });

  // browsers open a dropped file unless both events are canceled
  test('beside box: does not open it', async () => {
    showForm();

    // `fireEvent` returns `false` for a canceled event
    expect(await fireEvent.dragOver(document.body)).toBe(false);
    expect(await drop(document.body, [file])).toBe(false);
    expect(fetch).not.toHaveBeenCalled();
  });
});

describe('file dragged', () => {
  test('marks box until it leaves', async () => {
    const { box } = showForm();
    expect(box.hasAttribute('data-dragging')).toBe(false);

    await fireEvent.dragOver(box);
    expect(box.hasAttribute('data-dragging')).toBe(true);

    await fireEvent.dragLeave(box);
    expect(box.hasAttribute('data-dragging')).toBe(false);
  });
});
