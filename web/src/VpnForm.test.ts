import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import VpnForm from './VpnForm.svelte';
import type { VpnFailure, VpnStep } from './vpn';

const fetch = vi.fn<typeof globalThis.fetch>();
const onconnected = vi.fn();
const onloggedout = vi.fn();
const onfailed = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('fetch', fetch);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const file = new File(['\ufeff[Interface]\r\n'], 'wg.conf');

function answerWith(status: number, body: object | null = null) {
  fetch.mockResolvedValueOnce(
    new Response(body && JSON.stringify(body), { status }),
  );
}

function showForm(status?: VpnStep | VpnFailure) {
  const { unmount } = render(VpnForm, {
    status,
    onconnected,
    onloggedout,
    onfailed,
  });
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

    await screen.findByText('Connecting');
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
    expect(screen.queryByText('Connecting')).toBeNull();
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
    await screen.findByText('Connecting');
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

      for (const report of [onconnected, onloggedout, onfailed]) {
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
    await screen.findByText('Connecting');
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

    await screen.findByText('Connecting');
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

describe('test running', () => {
  function expectStep(box: Element, step: string) {
    expect(box.textContent.replace(/\s+/g, ' ').trim()).toBe(step);
    expect(box.querySelector('canvas')).toBeTruthy();
    expect(box.querySelector('input')?.disabled).toBe(true);
    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
  }

  async function nextAnswer(status: number, body: object | null = null) {
    answerWith(status, body);
    await vi.advanceTimersByTimeAsync(1000);
  }

  beforeEach(() => {
    vi.useFakeTimers();
  });

  test('after save: shows file name and each step', async () => {
    const { input, box } = showForm();
    answerWith(204);
    await choose(input);
    await vi.advanceTimersByTimeAsync(10);
    expectStep(box, 'wg.conf Connecting');

    await nextAnswer(200, { status: 'connecting' });
    expectStep(box, 'wg.conf Connecting');

    await nextAnswer(200, { status: 'testing' });
    expectStep(box, 'wg.conf Testing');
    expect(fetch.mock.lastCall).toEqual(['/api/vpn/status', { method: 'GET' }]);
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  test('after reload: shows step without file name', () => {
    expectStep(showForm('testing').box, 'Testing');
  });

  test('goes back to an earlier step: shows it', async () => {
    const { box } = showForm('testing');
    await nextAnswer(200, { status: 'connecting' });
    expectStep(box, 'Connecting');

    await nextAnswer(200, { status: 'testing' });
    expectStep(box, 'Testing');
  });

  test('file dropped: changes nothing', async () => {
    const { box } = showForm('connecting');
    await fireEvent.dragOver(box);
    expect(box.hasAttribute('data-dragging')).toBe(false);
    await drop(box, [file]);
    await drop(box, [file, file]);
    expectStep(box, 'Connecting');
    expect(fetch).not.toHaveBeenCalled();

    await nextAnswer(200, { status: 'failed', reason: 'no_connection' });
    expect(box.hasAttribute('data-dragging')).toBe(false);
  });

  test('fails twice: replaces reason', async () => {
    const { input, box } = showForm('testing');
    await nextAnswer(200, { status: 'failed', reason: 'no_connection' });
    answerWith(204);
    await choose(input);
    await vi.advanceTimersByTimeAsync(10);
    expectStep(box, 'wg.conf Connecting');
    expect(document.querySelector('#file-error')).toBeNull();

    const server = `${'a'.repeat(249)}.com`;
    await nextAnswer(200, {
      status: 'failed',
      reason: 'server_not_found',
      server,
    });
    await vi.advanceTimersByTimeAsync(5000);

    expect(document.querySelector('#file-error')?.textContent.trim()).toBe(
      `Can’t find the VPN server ${server}`,
    );
    expect(box.textContent).not.toContain('wg.conf');
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  test('connected: reports it and stops polling', async () => {
    showForm('testing');
    await nextAnswer(200, { status: 'connected' });
    await vi.advanceTimersByTimeAsync(5000);

    expect(onconnected).toHaveBeenCalledOnce();
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('slow answer: sends 1 request at a time', async () => {
    showForm('connecting');
    fetch.mockReturnValue(new Promise(() => {}));
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).toHaveBeenCalledOnce();
  });

  test.each([
    [{ reason: 'no_connection' }, 'No connection to the VPN server'],
    [
      { reason: 'address_not_hidden' },
      'The VPN doesn’t hide this server’s address',
    ],
    [{ reason: 'traffic_without_vpn' }, 'Traffic gets out without the VPN'],
    [
      { reason: 'server_not_found', server: 'vpn.example.com' },
      'Can’t find the VPN server vpn.example.com',
    ],
    [{ reason: 'no_public_ip' }, 'JACKTV_PUBLIC_IP isn’t an IPv4 address'],
    [{ reason: 'internal' }, 'Server error'],
  ])('failed with %j: shows reason below box', async (failure, text) => {
    const { input, box } = showForm('testing');
    await nextAnswer(200, { status: 'failed', ...failure });
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).toHaveBeenCalledOnce();
    vi.useRealTimers();
    await expectError(input, text);
    expect(box.contains(screen.getByText(text))).toBe(false);
    expect(box.querySelector('canvas')).toBeNull();
  });

  test('file gone: shows empty box', async () => {
    const { input } = showForm('testing');
    await nextAnswer(404);

    expect(input.disabled).toBe(false);
    expect(input.hasAttribute('aria-invalid')).toBe(false);
  });

  test('session ended: reports it', async () => {
    showForm('testing');
    await nextAnswer(401);

    expect(onloggedout).toHaveBeenCalledOnce();
  });

  test('server gone: reports Server unreachable', async () => {
    showForm('testing');
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).toHaveBeenCalledOnce();
    expect(onfailed.mock.lastCall?.[0]).toMatchObject({
      title: 'Server unreachable',
      detail: 'GET /api/vpn/status got no answer',
    });
  });

  test.each([
    [500, null],
    [200, null],
    [200, { status: 'other' }],
    [200, { status: 'failed' }],
    [200, { status: 'failed', reason: 'other' }],
    [200, { status: 'failed', reason: 'toString' }],
    [200, { status: ['connecting'] }],
    [200, { status: 'failed', reason: 'server_not_found' }],
  ])('answer %i with %j: reports Server error', async (status, body) => {
    showForm('testing');
    await nextAnswer(status, body);

    expect(onfailed.mock.lastCall?.[0]).toMatchObject({
      title: 'Server error',
      detail: `GET /api/vpn/status returned ${status}`,
    });
  });

  test('form gone: stops polling', async () => {
    const { unmount } = showForm('testing');
    unmount();
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).not.toHaveBeenCalled();
  });

  test('form gone before answer: reports nothing', async () => {
    const { unmount } = showForm('testing');
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await vi.advanceTimersByTimeAsync(1000);

    unmount();
    resolve(Response.json({ status: 'connected' }));
    await vi.advanceTimersByTimeAsync(5000);

    expect(onconnected).not.toHaveBeenCalled();
    expect(fetch).toHaveBeenCalledOnce();
  });
});

describe('test failed', () => {
  test('after reload: shows reason and accepts new file', async () => {
    const { input } = showForm({ reason: 'no_connection' });
    const text = 'No connection to the VPN server';

    expect(screen.getByText(text)).toBeTruthy();
    expect(input.getAttribute('aria-invalid')).toBe('true');

    answerWith(204);
    await choose(input);

    await screen.findByText('Connecting');
    expect(screen.queryByText(text)).toBeNull();
  });

  test('2 files dropped: replaces reason', async () => {
    const { input, box } = showForm({ reason: 'no_connection' });
    await drop(box, [file, file]);

    await expectError(input, 'Drop 1 file');
    expect(screen.queryByText('No connection to the VPN server')).toBeNull();
  });
});
