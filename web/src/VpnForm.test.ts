import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import {
  afterEach,
  beforeEach,
  describe,
  expect,
  onTestFinished,
  test,
  vi,
} from 'vitest';

import VpnForm from './VpnForm.svelte';
import { failedStatus, finishedStatus, runningStatus } from './testVpnStatus';
import type { VpnStatus } from './vpn';

const fetch = vi.fn<typeof globalThis.fetch>();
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

const starting = runningStatus('start_gluetun', 'start_unit');
const startingAgain = { ...starting, finished_before: true };
const withName = { ...starting, file_name: 'wg.conf' };
const startText = 'systemctl start jacktv-vpn';
const startFailed = failedStatus(
  'start_gluetun',
  'start_unit',
  'no_connection',
  { type: 'exit_code', unit: 'jacktv-vpn', code: 1 },
);
const startFailedText = 'jacktv-vpn: exit code 1';
const jackuiFailed = failedStatus(
  'start_jackui',
  'start_jackui',
  'app_not_started',
  { type: 'exit_code', unit: 'jacktv-jackui', code: 1 },
);

function stopped(nextTrySeconds: number) {
  return failedStatus(
    'check_address',
    'request_through_vpn',
    'no_connection',
    { type: 'no_answer', seconds: 10 },
    nextTrySeconds,
  );
}

const jackuiStopped: VpnStatus = {
  ...jackuiFailed,
  finished_before: true,
  next_try_seconds: 60,
};

const file = new File(['\ufeff[Interface]\r\n'], 'wg.conf');

function answerWith(status: number, body: object | null = null) {
  fetch.mockResolvedValueOnce(
    new Response(body && JSON.stringify(body), { status }),
  );
}

function showForm(status?: VpnStatus) {
  const { unmount } = render(VpnForm, {
    status,
    onloggedout,
    onfailed,
  });
  // the box doesn't have an input while the VPN test runs
  const input = document.querySelector<HTMLInputElement>('input')!;

  return { input, box: input?.closest('label')!, unmount };
}

function choose(input: HTMLInputElement, chosen = file) {
  return fireEvent.change(input, { target: { files: [chosen] } });
}

function drop(target: Element, files: File[]) {
  return fireEvent.drop(target, { dataTransfer: { files } });
}

function rows() {
  return screen
    .getAllByRole('listitem')
    .map((row) => row.textContent.replace(/\s+/g, ' ').trim());
}

/** Expects the 5 steps with 1 of them marked as failed and buttons for another run. */
async function expectFailedRow(text: string) {
  const row = (await screen.findByText(text)).closest('li');

  expect(rows().length).toBe(5);
  expect(Array.from(document.querySelectorAll('li[data-failed]'))).toEqual([
    row,
  ]);
  const tryAgain = screen.getByRole('button', { name: 'Try again' });
  await waitFor(() => expect(document.activeElement).toBe(tryAgain));
  expect(screen.getByLabelText<HTMLInputElement>('New file').disabled).toBe(
    false,
  );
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
    answerWith(200, starting);
    await choose(input);

    await screen.findByText(startText);
    expect(fetch.mock.calls).toEqual([
      [
        '/api/vpn/file?name=wg.conf',
        {
          method: 'PUT',
          headers: { 'Content-Type': 'text/plain' },
          body: await file.arrayBuffer(),
        },
      ],
      ['/api/vpn/status', { method: 'GET' }],
    ]);
  });

  test('special characters in name: encodes them', async () => {
    const { input } = showForm();
    answerWith(204);
    answerWith(200, starting);
    await choose(input, new File([], 'Büro & 1+1 #2.conf'));

    await screen.findByText(startText);
    expect(fetch.mock.calls[0][0]).toBe(
      '/api/vpn/file?name=B%C3%BCro%20%26%201%2B1%20%232.conf',
    );
  });

  test('half of an emoji in name: puts file', async () => {
    const { input } = showForm();
    answerWith(204);
    answerWith(200, starting);
    const half = new File([], 'wg.conf');
    Object.defineProperty(half, 'name', { value: 'wg\ud83c.conf' });
    await choose(input, half);

    await screen.findByText(startText);
    expect(fetch.mock.calls[0][0]).toBe('/api/vpn/file?name=wg%EF%BF%BD.conf');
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
    expect(fetch).toHaveBeenCalledOnce();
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
    answerWith(200, starting);
    resolve(new Response(null, { status: 204 }));
    await screen.findByText(startText);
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

      for (const report of [onloggedout, onfailed]) {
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
    answerWith(200, starting);
    const chosen = choose(input, slow);
    const dropped = drop(box, [file]);
    const droppedTwo = drop(box, [file, file]);
    await Promise.all([chosen, dropped, droppedTwo]);

    expect(screen.getByText('slow.conf')).toBeTruthy();
    finish();
    await screen.findByText(startText);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(fetch.mock.calls[0][1]?.body).toHaveProperty('byteLength', 1);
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
    answerWith(200, starting);
    await drop(box, [file]);

    await screen.findByText(startText);
    expect(fetch).toHaveBeenCalledTimes(2);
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
  async function nextAnswer(status: number, body: object | null = null) {
    answerWith(status, body);
    await vi.advanceTimersByTimeAsync(250);
  }

  beforeEach(() => {
    vi.useFakeTimers();
  });

  test('shows all rows with noise', () => {
    showForm(starting);

    expect(rows()).toEqual([
      'Start Gluetun 0.0 s systemctl start jacktv-vpn',
      'Check address',
      'Check kill switch',
      'Start Jackett',
      'Start JackUI',
    ]);
    expect(document.querySelectorAll('li canvas').length).toBe(5);
    expect(document.querySelector('input')).toBeNull();
    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
  });

  test('step done: shows result and clears noise of its row', () => {
    showForm(runningStatus('check_address', 'request_through_vpn', 960));

    expect(rows()).toEqual([
      'Start Gluetun 1.2 s connected to nl1.example.com',
      'Check address 1.0 s GET 203.0.113.5/whoami through the VPN',
      'Check kill switch',
      'Start Jackett',
      'Start JackUI',
    ]);
    const noise = document.querySelectorAll('li canvas');
    expect(
      Array.from(noise, (canvas) => canvas.classList.contains('opacity-0')),
    ).toEqual([true, false, false, false, false]);
  });

  test.each([
    ['start_gluetun', 'look_up_server', 'look up nl1.example.com'],
    ['start_gluetun', 'stop_unit', 'systemctl stop jacktv-vpn'],
    ['start_gluetun', 'start_unit', 'systemctl start jacktv-vpn'],
    [
      'check_address',
      'request_through_vpn',
      'GET 203.0.113.5/whoami through the VPN',
    ],
    ['check_kill_switch', 'stop_tunnel', 'stop tunnel'],
    [
      'check_kill_switch',
      'request_without_tunnel',
      'GET 203.0.113.5/whoami without the tunnel',
    ],
    ['check_kill_switch', 'start_tunnel', 'start tunnel'],
    [
      'check_kill_switch',
      'request_through_vpn',
      'GET 203.0.113.5/whoami through the VPN',
    ],
    ['start_jackett', 'start_jackett', 'systemctl start jacktv-jackett'],
    ['start_jackui', 'start_postgres', 'systemctl start jacktv-postgres'],
    ['start_jackui', 'start_jackui', 'systemctl start jacktv-jackui'],
    ['start_jackui', 'request_health', 'GET 127.0.0.1:8989/healthz'],
  ] as const)('%s with %s: shows it', async (step, action, text) => {
    showForm(starting);
    await nextAnswer(200, runningStatus(step, action));

    expect(screen.getByText(text)).toBeTruthy();
  });

  test('step failed: shows rows until the VPN stops', async () => {
    showForm({ ...startFailed, status: 'running', reason: undefined });

    expect(rows()[0]).toBe('Start Gluetun 0.5 s systemctl start jacktv-vpn');
    expect(document.querySelector('input')).toBeNull();

    answerWith(200, startFailed);
    await vi.advanceTimersByTimeAsync(250);
    vi.useRealTimers();
    await expectFailedRow(startFailedText);
  });

  test('app failed: shows rows until the apps stop', async () => {
    showForm({ ...jackuiFailed, status: 'running', reason: undefined });

    expect(rows()[4]).toBe('Start JackUI 0.5 s systemctl start jacktv-jackui');
    expect(screen.queryByRole('button')).toBeNull();

    await nextAnswer(200, jackuiFailed);
    expect(rows()[4]).toBe('Start JackUI jacktv-jackui: exit code 1');
    expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
    await vi.advanceTimersByTimeAsync(5000);
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('polls 4 times per second: counts time', async () => {
    showForm(starting);
    for (const [milliseconds, text] of [
      [250, '0.3 s'],
      [1500, '1.5 s'],
      [72040, '72.0 s'],
    ] as const) {
      await nextAnswer(
        200,
        runningStatus('start_gluetun', 'start_unit', milliseconds),
      );

      expect(screen.getByText(text)).toBeTruthy();
    }
    expect(fetch).toHaveBeenCalledTimes(3);
    expect(fetch.mock.lastCall).toEqual(['/api/vpn/status', { method: 'GET' }]);
  });

  test('step running: counts between answers', async () => {
    showForm(starting);
    fetch.mockReturnValue(new Promise(() => {}));
    await vi.advanceTimersByTimeAsync(50);

    for (const text of ['0.1 s', '0.2 s', '0.3 s', '0.4 s']) {
      await vi.advanceTimersByTimeAsync(100);

      expect(screen.getByText(text)).toBeTruthy();
    }
  });

  test('answer behind shown time: does not go back', async () => {
    showForm(runningStatus('start_gluetun', 'start_unit', 1000));
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await vi.advanceTimersByTimeAsync(700);
    expect(screen.getByText('1.7 s')).toBeTruthy();

    fetch.mockReturnValue(new Promise(() => {}));
    const lateAnswer = runningStatus('start_gluetun', 'start_unit', 1250);
    resolve(new Response(JSON.stringify(lateAnswer)));
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByText('1.7 s')).toBeTruthy();

    await vi.advanceTimersByTimeAsync(100);
    expect(screen.getByText('1.8 s')).toBeTruthy();
  });

  test.each([
    ['next step', runningStatus('check_address', 'request_through_vpn', 120)],
    ['new run', runningStatus('start_gluetun', 'start_unit', 120)],
  ])('%s: counts from its own time', async (_, status) => {
    showForm(runningStatus('start_gluetun', 'start_unit', 5000));
    await nextAnswer(200, status);
    expect(screen.getByText('0.1 s')).toBeTruthy();

    fetch.mockReturnValue(new Promise(() => {}));
    await vi.advanceTimersByTimeAsync(150);
    expect(screen.getByText('0.3 s')).toBeTruthy();
  });

  test('step done: shows time of the server', async () => {
    showForm(runningStatus('start_gluetun', 'start_unit', 5000));
    await nextAnswer(200, runningStatus('check_address', null));

    expect(rows()[0]).toBe('Start Gluetun 1.2 s connected to nl1.example.com');
  });

  test('finished: stops counting', async () => {
    showForm(runningStatus('start_jackui', 'request_health'));
    await nextAnswer(200, finishedStatus);

    // only the next poll is left
    expect(vi.getTimerCount()).toBe(1);
  });

  test('announces steps without their time', async () => {
    showForm(starting);
    const announcement = screen.getByRole('status');
    expect(announcement.textContent).toBe('Start Gluetun');

    await nextAnswer(200, runningStatus('start_gluetun', 'start_unit', 900));
    expect(announcement.textContent).toBe('Start Gluetun');

    await nextAnswer(200, runningStatus('check_kill_switch', 'stop_tunnel'));
    expect(announcement.textContent).toBe('Check kill switch');

    await nextAnswer(200, finishedStatus);
    expect(announcement.textContent).toBe('Setup finished');
  });

  test('after save: shows file name instead of hint', async () => {
    const { input } = showForm();
    answerWith(204);
    answerWith(200, withName);
    await choose(input);
    await vi.advanceTimersByTimeAsync(10);

    expect(screen.getByText('wg.conf')).toBeTruthy();
    expect(document.querySelector('#file-hint')).toBeNull();
  });

  test('after reload: shows name of uploaded file', () => {
    showForm(withName);

    expect(screen.getByText('wg.conf')).toBeTruthy();
    expect(screen.queryByText('wg0.conf')).toBeNull();
  });

  test('markup in name: shows it as text', () => {
    showForm({ ...withName, file_name: '<b>wg</b>.conf' });

    expect(screen.getByText('<b>wg</b>.conf')).toBeTruthy();
  });

  test('file replaced on the server: shows wg0.conf', async () => {
    showForm(withName);
    await nextAnswer(200, starting);

    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(screen.queryByText('wg.conf')).toBeNull();
  });

  test('no known name: shows wg0.conf', () => {
    showForm(starting);

    expect(screen.getByText('wg0.conf')).toBeTruthy();
  });

  test('file dropped: changes nothing', async () => {
    showForm(starting);
    const list = screen.getByRole('list');
    await fireEvent.dragOver(list);
    await drop(list, [file]);

    expect(rows().length).toBe(5);
    expect(fetch).not.toHaveBeenCalled();
  });

  test('fails twice: replaces reason', async () => {
    showForm(starting);
    await nextAnswer(200, startFailed);
    answerWith(204);
    answerWith(200, withName);
    await choose(document.querySelector('input')!);
    await vi.advanceTimersByTimeAsync(10);
    expect(screen.getByText('wg.conf')).toBeTruthy();
    expect(document.querySelector('#file-error')).toBeNull();

    const server = `${'a'.repeat(249)}.com`;
    await nextAnswer(200, {
      ...failedStatus('start_gluetun', 'look_up_server', 'server_not_found'),
      server,
      file_name: 'wg.conf',
    });
    await vi.advanceTimersByTimeAsync(5000);

    vi.useRealTimers();
    await expectFailedRow(`can’t find ${server}`);
    expect(screen.getByText('wg.conf')).toBeTruthy();
    expect(fetch).toHaveBeenCalledTimes(4);
  });

  test('finished: shows results', async () => {
    showForm(runningStatus('start_jackui', 'request_health'));
    await nextAnswer(200, finishedStatus);

    expect(screen.getByRole('heading').textContent).toBe('Setup finished');
    expect(rows()).toEqual([
      'Start Gluetun 1.2 s connected to nl1.example.com',
      'Check address 1.2 s 198.51.100.7 instead of 203.0.113.5',
      'Check kill switch 1.2 s blocks traffic without the tunnel',
      'Start Jackett 1.2 s search runs',
      'Start JackUI 1.2 s player and database run',
    ]);
    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('slow answer: sends 1 request at a time', async () => {
    showForm(starting);
    fetch.mockReturnValue(new Promise(() => {}));
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).toHaveBeenCalledOnce();
  });

  test.each([
    [startFailed, startFailedText],
    [
      failedStatus('start_gluetun', 'look_up_server', 'server_not_found'),
      'can’t find nl1.example.com',
    ],
    [
      failedStatus('start_gluetun', null, 'no_public_ip'),
      'JACKTV_PUBLIC_IP isn’t an IPv4 address',
    ],
    [
      failedStatus('start_gluetun', null, 'internal', {
        type: 'file',
        operation: 'read',
        file: 'vpn.env',
        error: 'Permission denied (os error 13)',
      }),
      'can’t read vpn.env: Permission denied (os error 13)',
    ],
    [
      failedStatus('check_address', 'request_through_vpn', 'no_connection', {
        type: 'no_answer',
        seconds: 10,
      }),
      '/whoami: no answer for 10 s',
    ],
    [
      failedStatus(
        'check_address',
        'request_through_vpn',
        'address_not_hidden',
      ),
      'the VPN doesn’t hide 203.0.113.5',
    ],
    [
      failedStatus(
        'check_kill_switch',
        'request_without_tunnel',
        'kill_switch_failed',
      ),
      'traffic gets out without the tunnel',
    ],
    [
      failedStatus('check_kill_switch', 'start_tunnel', 'no_connection', {
        type: 'http_status',
        status: 401,
        seconds: null,
      }),
      '/v1/vpn/status: status 401',
    ],
  ])(
    'failed with $reason: marks failed row and offers another run',
    async (failure, text) => {
      showForm(starting);
      await nextAnswer(200, failure);
      await vi.advanceTimersByTimeAsync(5000);

      expect(fetch).toHaveBeenCalledOnce();
      vi.useRealTimers();
      await expectFailedRow(text);
      expect(screen.getByRole('status').textContent).toContain(text);
    },
  );

  test('file gone: shows empty box', async () => {
    showForm(starting);
    await nextAnswer(404);

    const input = document.querySelector('input')!;
    expect(input.disabled).toBe(false);
    expect(input.hasAttribute('aria-invalid')).toBe(false);
  });

  test('session ended: reports it', async () => {
    showForm(starting);
    await nextAnswer(401);

    expect(onloggedout).toHaveBeenCalledOnce();
  });

  test('server gone: reports Server unreachable', async () => {
    showForm(starting);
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
    [200, { status: 'running' }],
    [200, { ...starting, status: 'other' }],
    [200, { ...starting, finished_before: undefined }],
    [200, { ...starting, file_name: undefined }],
    [200, { ...starting, steps: [] }],
    [200, { ...starting, steps: starting.steps.slice(0, 3) }],
    [200, runningStatus('start_jackui', 'other' as 'start_jackui')],
    [200, { ...starting, steps: [{ name: 'other', state: 'running' }] }],
    [200, { ...startFailed, reason: undefined }],
    [200, { ...startFailed, reason: 'toString' }],
    [200, { ...startFailed, cause: undefined }],
    [200, { ...startFailed, cause: { type: 'toString' } }],
    [200, { ...startFailed, steps: starting.steps }],
    [200, { ...startFailed, next_try_seconds: undefined }],
  ])('answer %i with %j: reports Server error', async (status, body) => {
    showForm(starting);
    await nextAnswer(status, body);

    expect(onfailed.mock.lastCall?.[0]).toMatchObject({
      title: 'Server error',
      detail: `GET /api/vpn/status returned ${status}`,
    });
  });

  test('form gone: stops polling and counting', async () => {
    const { unmount } = showForm(starting);
    unmount();
    expect(vi.getTimerCount()).toBe(0);
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).not.toHaveBeenCalled();
  });

  test('form gone before answer: reports nothing', async () => {
    const { unmount } = showForm(starting);
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await vi.advanceTimersByTimeAsync(250);

    unmount();
    resolve(new Response(null, { status: 401 }));
    await vi.advanceTimersByTimeAsync(5000);

    expect(onloggedout).not.toHaveBeenCalled();
    expect(fetch).toHaveBeenCalledOnce();
  });
});

describe('test failed', () => {
  test('Try again pressed: posts to /api/apps/start', async () => {
    showForm(startFailed);
    answerWith(204);
    answerWith(200, starting);
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

    await screen.findByText(startText);
    expect(fetch.mock.calls).toEqual([
      ['/api/apps/start', { method: 'POST' }],
      ['/api/vpn/status', { method: 'GET' }],
    ]);
  });

  test('Try again pressed: blocks New file', async () => {
    const { input, box } = showForm(startFailed);
    fetch.mockReturnValue(new Promise(() => {}));
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

    expect(screen.getByLabelText('New file')).toBe(input);
    expect(input.disabled).toBe(true);
    await drop(box, [file]);
    await drop(box, [file, file]);
    expect(rows().length).toBe(5);
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('shows New file next to file name', () => {
    const { box } = showForm(startFailed);

    expect(box.parentElement!.textContent.trim()).toMatch(
      /^wg0\.conf\s+New file$/,
    );
  });

  test('focus on another element: keeps it', async () => {
    vi.useFakeTimers();
    showForm(starting);
    const other = document.body.appendChild(document.createElement('button'));
    onTestFinished(() => other.remove());
    other.focus();
    answerWith(200, startFailed);
    await vi.advanceTimersByTimeAsync(250);

    expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
    expect(document.activeElement).toBe(other);
  });

  test('after reload: marks failed row and accepts new file', async () => {
    const { input } = showForm(startFailed);

    expect(rows()[0]).toBe(`Start Gluetun ${startFailedText}`);
    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(screen.queryByText('Drop or choose a WireGuard file')).toBeNull();

    answerWith(204);
    answerWith(200, starting);
    await choose(input);

    await screen.findByText(startText);
    expect(screen.queryByText(startFailedText)).toBeNull();
  });

  test('new file too large: shows error below box', async () => {
    const { input } = showForm(startFailed);
    answerWith(413);
    await choose(input);

    const text = 'The file is too large';
    await screen.findByText(text);
    await expectError(document.querySelector('input')!, text);
    expect(screen.queryByRole('list')).toBeNull();
    expect(screen.queryByText('wg.conf')).toBeNull();
  });

  test('2 files dropped on New file: shows error below box', async () => {
    const { box } = showForm(startFailed);
    await drop(box, [file, file]);

    await screen.findByText('Drop 1 file');
    await expectError(document.querySelector('input')!, 'Drop 1 file');
    expect(screen.queryByRole('list')).toBeNull();
  });
});

describe('setup finished', () => {
  test('after reload: shows results', () => {
    showForm(finishedStatus);

    expect(screen.getByRole('heading').textContent).toBe('Setup finished');
    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(screen.getAllByRole('listitem').length).toBe(5);
  });

  test('polls every 5 s: shows stopped apps', async () => {
    vi.useFakeTimers();
    showForm(finishedStatus);
    answerWith(200, finishedStatus);
    await vi.advanceTimersByTimeAsync(4999);
    expect(fetch).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(fetch).toHaveBeenCalledOnce();

    answerWith(200, stopped(30));
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
  });

  test('VPN stops: shows Apps stopped before the run ends', async () => {
    vi.useFakeTimers();
    showForm(finishedStatus);
    answerWith(200, {
      ...stopped(30),
      status: 'running',
      reason: undefined,
      next_try_seconds: undefined,
    });
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
  });

  test('server gone for 2 polls: keeps results and polls again', async () => {
    vi.useFakeTimers();
    showForm(finishedStatus);
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    answerWith(502);
    await vi.advanceTimersByTimeAsync(10000);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('heading').textContent).toBe('Setup finished');

    answerWith(200, stopped(30));
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(onfailed).not.toHaveBeenCalled();
  });
});

describe('apps stopped', () => {
  async function nextAnswer(body: object) {
    answerWith(200, body);
    await vi.advanceTimersByTimeAsync(1000);
  }

  beforeEach(() => {
    vi.useFakeTimers();
  });

  test('shows cause, next try and buttons', () => {
    showForm(stopped(28));

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(screen.getByText('Next try in 28 s')).toBeTruthy();
    expect(screen.queryByText('wg0.conf')).toBeNull();
    expect(rows()).toEqual([
      'Start Gluetun 1.2 s connected to nl1.example.com',
      'Check address /whoami: no answer for 10 s',
      'Check kill switch',
      'Start Jackett',
      'Start JackUI',
    ]);
    expect(document.querySelectorAll('li[data-failed]').length).toBe(1);
    expect(screen.getByLabelText('New file')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Show report' })).toBeTruthy();
  });

  test('polls every second: counts down silently', async () => {
    showForm(stopped(62));
    const announcement = screen.getByRole('status');
    const text = announcement.textContent;

    for (const [seconds, line] of [
      [61, 'Next try in 1 min'],
      [60, 'Next try in 1 min'],
      [59, 'Next try in 59 s'],
    ] as const) {
      await nextAnswer(stopped(seconds));

      expect(screen.getByText(line)).toBeTruthy();
      expect(announcement.textContent).toBe(text);
    }
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  test('slow answers: still polls every second', async () => {
    showForm(stopped(30));
    fetch.mockImplementation(async () => {
      await new Promise((done) => setTimeout(done, 400));
      return new Response(JSON.stringify(stopped(20)));
    });
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).toHaveBeenCalledTimes(5);
  });

  test.each([
    ['countdown', stopped(30)],
    ['next run', startingAgain],
  ])('server gone during %s: polls again', async (_, status) => {
    showForm(stopped(31));
    await nextAnswer(status);
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    fetch.mockImplementation(
      async () => new Response(JSON.stringify(stopped(28))),
    );
    await vi.advanceTimersByTimeAsync(2000);

    expect(screen.getByText('Next try in 28 s')).toBeTruthy();
    expect(onfailed).not.toHaveBeenCalled();
  });

  test('counts down: keeps focus', async () => {
    showForm(stopped(30));
    const report = screen.getByRole('button', { name: 'Show report' });
    report.focus();

    await nextAnswer(stopped(29));

    expect(document.activeElement).toBe(report);
  });

  test('next run fails: does not focus Try again', async () => {
    showForm(startingAgain);
    await nextAnswer(stopped(30));

    expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
    expect(document.activeElement).toBe(document.body);
  });

  test('next run: keeps heading until it finishes', async () => {
    showForm(stopped(1));
    await nextAnswer(startingAgain);
    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(rows()[0]).toBe('Start Gluetun 0.0 s systemctl start jacktv-vpn');

    await nextAnswer(finishedStatus);
    expect(screen.getByRole('heading').textContent).toBe('Setup finished');
  });

  test('app failed: offers Try again', () => {
    showForm(jackuiStopped);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(screen.getByText('Next try in 1 min')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
  });

  test('next run: keeps report open', async () => {
    HTMLDialogElement.prototype.showModal = vi.fn();
    showForm(stopped(2));
    fetch.mockResolvedValueOnce(new Response('report text'));
    await fireEvent.click(screen.getByRole('button', { name: 'Show report' }));
    await vi.advanceTimersByTimeAsync(0);

    await nextAnswer(startingAgain);

    expect(document.querySelector('textarea')?.value).toBe('report text');
    expect(screen.queryByRole('button', { name: 'Show report' })).toBeNull();
  });

  test.each(['New file', 'Try again'])(
    '%s during a poll: ignores its old answer',
    async (name) => {
      const { input } = showForm(
        name === 'New file' ? stopped(30) : jackuiStopped,
      );
      const poll = Promise.withResolvers<Response>();
      fetch.mockReturnValueOnce(poll.promise);
      await vi.advanceTimersByTimeAsync(1000);
      answerWith(204);
      answerWith(200, starting);
      await (name === 'New file'
        ? choose(input)
        : fireEvent.click(screen.getByRole('button', { name })));
      await vi.advanceTimersByTimeAsync(10);

      poll.resolve(new Response(JSON.stringify(stopped(29))));
      await vi.advanceTimersByTimeAsync(10);

      expect(screen.getByText(startText)).toBeTruthy();
      expect(fetch).toHaveBeenCalledTimes(3);
    },
  );

  test.each([
    ['running', startingAgain],
    ['finished', finishedStatus],
    ['failed at an app', jackuiStopped],
  ])(
    'next run %s while file dialog is open: puts chosen file',
    async (_, nextStatus) => {
      const { input, box } = showForm(stopped(1));
      await fireEvent.click(input);
      await nextAnswer(nextStatus);
      expect(box.hidden).toBe(true);

      answerWith(204);
      answerWith(200, withName);
      await choose(input);
      await vi.advanceTimersByTimeAsync(10);

      expect(fetch.mock.calls[1][0]).toBe('/api/vpn/file?name=wg.conf');
      expect(screen.getByText('wg.conf')).toBeTruthy();
      expect(document.querySelector('input')).toBeNull();
    },
  );

  test('file dialog canceled during next run: removes New file', async () => {
    const { input } = showForm(stopped(1));
    await fireEvent.click(input);
    await nextAnswer(startingAgain);

    await fireEvent(input, new Event('cancel'));

    expect(document.querySelector('input')).toBeNull();
  });

  test('2 failed runs in a row: counts down again', async () => {
    showForm(stopped(1));
    await nextAnswer(startingAgain);
    await nextAnswer(stopped(60));

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(screen.getByText('Next try in 1 min')).toBeTruthy();
    await nextAnswer(stopped(59));
    expect(screen.getByText('Next try in 59 s')).toBeTruthy();
  });

  test('next run fails without next try: stops polling', async () => {
    showForm(stopped(1));
    await nextAnswer(startFailed);
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
    expect(screen.getByText('wg0.conf')).toBeTruthy();
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('form gone: stops polling', async () => {
    const { unmount } = showForm(stopped(30));
    unmount();
    await vi.advanceTimersByTimeAsync(5000);

    expect(fetch).not.toHaveBeenCalled();
  });

  test('after reload during next run: shows Apps stopped', () => {
    showForm(startingAgain);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
  });

  test('new file in another tab: shows Add your VPN', async () => {
    showForm(stopped(30));
    await nextAnswer(starting);

    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
  });

  test('Try again pressed: keeps heading', async () => {
    showForm(jackuiStopped);
    answerWith(204);
    answerWith(200, startingAgain);
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await vi.advanceTimersByTimeAsync(10);

    expect(screen.getByText(startText)).toBeTruthy();
    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
  });

  test('new file: shows Add your VPN', async () => {
    const { input } = showForm(stopped(30));
    answerWith(204);
    answerWith(200, starting);
    await choose(input);
    await vi.advanceTimersByTimeAsync(10);

    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
  });
});

describe('app failed', () => {
  function getTryAgain() {
    return screen.getByRole<HTMLButtonElement>('button', { name: 'Try again' });
  }

  function press() {
    return fireEvent.click(getTryAgain());
  }

  test.each([
    [
      failedStatus('start_jackett', 'start_jackett', 'app_not_started', {
        type: 'start_timeout',
        unit: 'jacktv-jackett',
        seconds: 90,
      }),
      'jacktv-jackett: not healthy after 90 s',
    ],
    [
      failedStatus('start_jackui', 'start_postgres', 'app_not_started', {
        type: 'not_running',
        unit: 'jacktv-vpn',
      }),
      'jacktv-vpn: not running',
    ],
    [jackuiFailed, 'jacktv-jackui: exit code 1'],
    [
      failedStatus('start_jackui', 'request_health', 'app_not_started', {
        type: 'http_status',
        status: 503,
        seconds: 120,
      }),
      '/healthz: status 503 for 120 s',
    ],
  ])(
    'after reload: marks failed row and keeps the others',
    async (status, text) => {
      vi.useFakeTimers();
      showForm(status);
      await vi.advanceTimersByTimeAsync(5000);

      expect(rows().length).toBe(5);
      expect(rows()[0]).toBe(
        'Start Gluetun 1.2 s connected to nl1.example.com',
      );
      const failedRow = screen.getByText(text).closest('li')!;
      expect(Array.from(document.querySelectorAll('li[data-failed]'))).toEqual([
        failedRow,
      ]);
      expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
      expect(screen.getByRole('status').textContent).toContain(text);
      expect(document.querySelector('input')).toBeNull();
      expect(fetch).not.toHaveBeenCalled();
    },
  );

  test('Try again pressed: posts to /api/apps/start and shows fresh rows', async () => {
    showForm(jackuiFailed);
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    const button = getTryAgain();
    expect(button.querySelector('canvas')).toBeNull();
    await press();

    expect(button.disabled).toBe(true);
    expect(button.querySelector('canvas')).toBeTruthy();
    expect(rows().length).toBe(5);

    answerWith(200, starting);
    resolve(new Response(null, { status: 204 }));
    await screen.findByText(startText);
    expect(fetch.mock.calls).toEqual([
      ['/api/apps/start', { method: 'POST' }],
      ['/api/vpn/status', { method: 'GET' }],
    ]);
    expect(rows()[4]).toBe('Start JackUI');
    expect(screen.queryByRole('button')).toBeNull();
  });

  test('fails again: accepts another try', async () => {
    showForm(jackuiFailed);
    answerWith(204);
    answerWith(200, jackuiFailed);
    await press();

    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(getTryAgain().disabled).toBe(false));
  });

  test('VPN test fails after Try again: offers New file too', async () => {
    showForm(jackuiFailed);
    answerWith(204);
    answerWith(200, startFailed);
    await press();

    await expectFailedRow(startFailedText);
  });

  test('file gone after Try again: shows empty box', async () => {
    showForm(jackuiFailed);
    answerWith(204);
    answerWith(404);
    await press();

    const box =
      await screen.findByLabelText<HTMLInputElement>(/WireGuard file/);
    expect(box.disabled).toBe(false);
    expect(screen.queryByRole('button')).toBeNull();
  });

  test('Try again pressed twice: posts once', async () => {
    showForm(jackuiFailed);
    fetch.mockReturnValue(new Promise(() => {}));
    await press();
    // `fireEvent` would also reach a disabled button
    getTryAgain().click();

    expect(fetch).toHaveBeenCalledOnce();
  });

  test('session ended: reports it', async () => {
    showForm(jackuiFailed);
    answerWith(401);
    await press();

    await waitFor(() => expect(onloggedout).toHaveBeenCalledOnce());
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('error 500: reports Server error', async () => {
    showForm(jackuiFailed);
    answerWith(500);
    await press();

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server error',
        detail: 'POST /api/apps/start returned 500',
      }),
    );
  });

  test('server gone: reports Server unreachable', async () => {
    showForm(jackuiFailed);
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await press();

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server unreachable',
        detail: 'POST /api/apps/start got no answer',
      }),
    );
  });

  test.each([204, 401, 500])(
    'form gone before answer %i: reports nothing',
    async (status) => {
      const { unmount } = showForm(jackuiFailed);
      const { promise, resolve } = Promise.withResolvers<Response>();
      fetch.mockReturnValueOnce(promise);
      await press();

      unmount();
      resolve(new Response(null, { status }));
      await new Promise((done) => setTimeout(done));

      expect(fetch).toHaveBeenCalledOnce();
      for (const report of [onloggedout, onfailed]) {
        expect(report).not.toHaveBeenCalled();
      }
    },
  );
});

describe('Show report', () => {
  function queryButton() {
    return screen.queryByRole<HTMLButtonElement>('button', {
      name: 'Show report',
    });
  }

  test.each([startFailed, jackuiFailed])(
    '%#: shown for failed run',
    (status) => {
      showForm(status);

      expect(queryButton()!.closest('li')!.matches('[data-failed]')).toBe(true);
    },
  );

  test.each([undefined, starting, finishedStatus])(
    '%#: hidden without a failed run',
    (status) => {
      showForm(status);

      expect(queryButton()).toBeNull();
    },
  );

  test('error about new file: hidden', async () => {
    const { box } = showForm(startFailed);
    await drop(box, [file, file]);

    expect(queryButton()).toBeNull();
  });

  test('new file while it loads: works after the next failure', async () => {
    const { box } = showForm(startFailed);
    fetch.mockReturnValueOnce(new Promise(() => {}));
    await fireEvent.click(queryButton()!);
    answerWith(204);
    answerWith(200, startFailed);
    await drop(box, [file]);
    await expectFailedRow(startFailedText);

    expect(queryButton()!.disabled).toBe(false);
  });

  test('new run since then: shows its steps', async () => {
    showForm(startFailed);
    answerWith(404);
    answerWith(200, starting);
    await fireEvent.click(queryButton()!);

    await screen.findByText(startText);
    expect(fetch.mock.calls.map(([address]) => address)).toEqual([
      '/api/vpn/report',
      '/api/vpn/status',
    ]);
  });

  test('pressed before Try again: polls 1 time per interval', async () => {
    vi.useFakeTimers();
    showForm(jackuiFailed);
    const report = Promise.withResolvers<Response>();
    fetch.mockImplementation(async (request) => {
      switch (request) {
        case '/api/vpn/report':
          return report.promise;
        case '/api/apps/start':
          return new Response(null, { status: 204 });
        default:
          return new Response(JSON.stringify(starting));
      }
    });
    await fireEvent.click(queryButton()!);
    await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    report.resolve(new Response(null, { status: 404 }));
    await vi.advanceTimersByTimeAsync(10);

    fetch.mockClear();
    await vi.advanceTimersByTimeAsync(1000);

    expect(fetch).toHaveBeenCalledTimes(4);
  });
});
