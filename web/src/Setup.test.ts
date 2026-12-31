import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import Setup from './Setup.svelte';
import { failedStatus, finishedStatus, runningStatus } from './testVpnStatus';

const fetch = vi.fn<typeof globalThis.fetch>();

beforeEach(() => {
  history.replaceState(null, '', '/#code');
  fetch.mockReset();
  vi.stubGlobal('fetch', fetch);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function answerWith(status: number, body: object | null = null) {
  fetch.mockResolvedValueOnce(
    new Response(body && JSON.stringify(body), { status }),
  );
}

function litBars() {
  return document.querySelectorAll('[data-lit]').length;
}

async function showForm() {
  answerWith(204);
  render(Setup);

  return {
    name: await screen.findByLabelText<HTMLInputElement>('Name'),
    password: screen.getByLabelText<HTMLInputElement>('Password'),
    button: screen.getByRole<HTMLButtonElement>('button'),
  };
}

function expectError(input: HTMLInputElement, text: string) {
  const error = screen.getByText(text);

  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(error.id).toBeTruthy();
  expect(input.getAttribute('aria-describedby')).toBe(error.id);
}

describe('link in address', () => {
  test('only posts code to /api/links/check', async () => {
    await showForm();

    expect(fetch.mock.calls).toEqual([
      [
        '/api/links/check',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"code":"code"}',
        },
      ],
    ]);
  });

  test('removes code from address bar', async () => {
    history.replaceState(null, '', '/setup?reload=1#code');
    await showForm();

    expect(location.pathname + location.search + location.hash).toBe(
      '/setup?reload=1',
    );
  });
});

describe('no link in address', () => {
  beforeEach(() => {
    history.replaceState(null, '', '/');
  });

  test('logged in as friend: shows name', async () => {
    answerWith(200, { name: 'bob', admin: false });
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Logged in as bob',
    );
    expect(screen.getByRole('button', { name: 'Log out' })).toBeTruthy();
    expect(litBars()).toBe(1);
    expect(fetch.mock.calls).toEqual([['/api/me', { method: 'GET' }]]);
  });

  test('not logged in: shows Log in', async () => {
    answerWith(401);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe('Log in');
    expect(screen.getByLabelText('Name')).toBeTruthy();
    expect(litBars()).toBe(0);
    expect(fetch.mock.calls).toEqual([['/api/me', { method: 'GET' }]]);
  });

  test('error 500: shows Server error', async () => {
    answerWith(500);
    render(Setup);

    expect(await screen.findByText('Server error')).toBeTruthy();
    expect(screen.getByText('GET /api/me returned 500')).toBeTruthy();
  });

  test('answer cut off: shows Server error', async () => {
    fetch.mockResolvedValueOnce(new Response('{"name":"ad'));
    render(Setup);

    expect(await screen.findByText('Server error')).toBeTruthy();
    expect(screen.getByText('GET /api/me returned 200')).toBeTruthy();
  });

  test.each(
    [{}, { name: 'ada' }, { name: 1 }, ['ada'], 'ada'].map((body) => [body]),
  )('answer %j: shows Server error', async (body) => {
    answerWith(200, body as object);
    render(Setup);

    expect(await screen.findByText('Server error')).toBeTruthy();
  });

  test('server gone: shows Server unreachable', async () => {
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    render(Setup);

    expect(await screen.findByText('Server unreachable')).toBeTruthy();
    expect(screen.getByText('GET /api/me got no answer')).toBeTruthy();
  });

  test.each([
    ['cookie saved: shows name', 200, 'Logged in as bob', 1],
    ['cookie not saved: shows Login failed', 401, 'Login failed', 0],
  ])('name and password right, %s', async (_, status, title, bars) => {
    answerWith(401);
    render(Setup);
    const name = await screen.findByLabelText('Name');
    await fireEvent.input(name, { target: { value: 'ada' } });
    await fireEvent.input(screen.getByLabelText('Password'), {
      target: { value: 'long password' },
    });
    answerWith(204);
    answerWith(status, { name: 'bob', admin: false });
    await fireEvent.click(screen.getByRole('button'));

    expect(await screen.findByText(title)).toBeTruthy();
    expect(litBars()).toBe(bars);
  });

  test('logged out: shows Log in', async () => {
    answerWith(200, { name: 'bob', admin: false });
    render(Setup);
    const button = await screen.findByRole('button', { name: 'Log out' });
    answerWith(204);
    await fireEvent.click(button);

    expect(await screen.findByLabelText('Name')).toBeTruthy();
    expect(screen.getByRole('heading').textContent).toBe('Log in');
    expect(litBars()).toBe(0);
  });
});

describe('logged in as admin', () => {
  beforeEach(() => {
    history.replaceState(null, '', '/');
    answerWith(200, { name: 'ada', admin: true });
  });

  test('no VPN file: shows Add your VPN', async () => {
    answerWith(404);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Add your VPN',
    );
    expect(screen.getByRole('button', { name: 'Log out' })).toBeTruthy();
    expect(litBars()).toBe(1);
    expect(fetch.mock.calls).toEqual([
      ['/api/me', { method: 'GET' }],
      ['/api/vpn/status', { method: 'GET' }],
    ]);
  });

  test('VPN test running: shows its steps', async () => {
    answerWith(200, runningStatus('start_gluetun', 'start_unit'));
    render(Setup);

    expect(await screen.findByText('systemctl start jacktv-vpn')).toBeTruthy();
    expect(screen.getByRole('heading').textContent).toBe('Add your VPN');
    expect(screen.getByRole('button', { name: 'Log out' })).toBeTruthy();
    expect(litBars()).toBe(2);
  });

  test('setup finished: shows results', async () => {
    answerWith(200, finishedStatus);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Setup finished',
    );
    expect(screen.getByText('blocks traffic without the tunnel')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Log out' })).toBeTruthy();
    expect(litBars()).toBe(7);
  });

  test('VPN test failed: marks failed step', async () => {
    answerWith(
      200,
      failedStatus('start_gluetun', 'look_up_server', 'server_not_found'),
    );
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Add your VPN',
    );
    expect(screen.getByText('can’t find nl1.example.com')).toBeTruthy();
    expect(litBars()).toBe(2);
  });

  test('session ended: shows Log in', async () => {
    answerWith(401);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe('Log in');
    expect(screen.queryByRole('button', { name: 'Log out' })).toBeNull();
    expect(litBars()).toBe(0);
  });

  test('error 500: shows Server error', async () => {
    answerWith(500);
    render(Setup);

    expect(await screen.findByText('Server error')).toBeTruthy();
    expect(screen.getByText('GET /api/vpn/status returned 500')).toBeTruthy();
  });

  test.each([
    ['session ended: shows Log in', 401, 'Log in', 0],
    ['error 500: shows Server error', 500, 'Server error', 0],
  ])('file chosen, %s', async (_, status, title, bars) => {
    answerWith(404);
    render(Setup);
    const input = await screen.findByLabelText(
      'Drop or choose a WireGuard file',
    );
    answerWith(status);
    await fireEvent.change(input, {
      target: { files: [new File([''], 'wg.conf')] },
    });

    await waitFor(() => expect(litBars()).toBe(bars));
    expect(await screen.findByRole('heading', { name: title })).toBeTruthy();
  });

  test('file saved: shows steps of the VPN test', async () => {
    answerWith(404);
    render(Setup);
    const input = await screen.findByLabelText(
      'Drop or choose a WireGuard file',
    );
    answerWith(204);
    answerWith(200, runningStatus('start_gluetun', 'look_up_server'));
    await fireEvent.change(input, {
      target: { files: [new File([''], 'wg.conf')] },
    });

    expect(await screen.findByText('look up nl1.example.com')).toBeTruthy();
    expect(litBars()).toBe(2);
  });

  test('logged out: shows Log in', async () => {
    answerWith(404);
    render(Setup);
    const button = await screen.findByRole('button', { name: 'Log out' });
    answerWith(204);
    await fireEvent.click(button);

    expect(await screen.findByLabelText('Name')).toBeTruthy();
  });
});

describe('VPN test running', () => {
  beforeEach(async () => {
    history.replaceState(null, '', '/');
    answerWith(200, { name: 'ada', admin: true });
    answerWith(200, runningStatus('start_gluetun', 'look_up_server'));
    vi.useFakeTimers();
    render(Setup);
    await vi.advanceTimersByTimeAsync(0);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  test('passes: lights 1 bar per success', async () => {
    expect(litBars()).toBe(2);

    for (const [status, bars] of [
      [runningStatus('start_gluetun', 'start_unit'), 2],
      [runningStatus('check_address', 'request_through_vpn'), 3],
      [runningStatus('check_kill_switch', 'stop_tunnel'), 4],
      [runningStatus('check_kill_switch', 'request_without_tunnel'), 4],
      [runningStatus('check_kill_switch', 'start_tunnel'), 4],
      [runningStatus('check_kill_switch', 'request_through_vpn'), 4],
      [runningStatus('start_jackett', 'start_jackett'), 5],
      [runningStatus('start_jackui', 'start_postgres'), 6],
      [runningStatus('start_jackui', 'request_health'), 6],
      [finishedStatus, 7],
    ] as const) {
      answerWith(200, status);
      await vi.advanceTimersByTimeAsync(250);
      expect(litBars()).toBe(bars);
    }
    expect(screen.getByRole('heading').textContent).toBe('Setup finished');
  });

  test('starts over: turns off bars and clears results', async () => {
    for (const [status, bars] of [
      [runningStatus('check_kill_switch', 'start_tunnel'), 4],
      [runningStatus('start_gluetun', 'stop_unit'), 2],
    ] as const) {
      answerWith(200, status);
      await vi.advanceTimersByTimeAsync(250);
      expect(litBars()).toBe(bars);
    }

    expect(screen.queryByText('connected to nl1.example.com')).toBeNull();
    expect(screen.getByText('systemctl stop jacktv-vpn')).toBeTruthy();
  });

  test('app fails: keeps bars of finished steps', async () => {
    answerWith(
      200,
      failedStatus('start_jackui', 'start_jackui', 'app_not_started', {
        type: 'not_running',
        unit: 'jacktv-vpn',
      }),
    );
    await vi.advanceTimersByTimeAsync(250);

    expect(screen.getByRole('button', { name: 'Try again' })).toBeTruthy();
    expect(litBars()).toBe(6);
  });

  test('VPN stops after setup: turns off bars of stopped steps', async () => {
    answerWith(200, finishedStatus);
    await vi.advanceTimersByTimeAsync(250);
    expect(litBars()).toBe(7);

    answerWith(
      200,
      failedStatus(
        'check_address',
        'request_through_vpn',
        'address_not_hidden',
        undefined,
        30,
      ),
    );
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Apps stopped');
    expect(litBars()).toBe(3);
  });

  test('VPN test fails: keeps bars of finished steps', async () => {
    answerWith(200, runningStatus('check_kill_switch', 'start_tunnel'));
    await vi.advanceTimersByTimeAsync(250);
    answerWith(
      200,
      failedStatus(
        'check_kill_switch',
        'request_without_tunnel',
        'kill_switch_failed',
      ),
    );
    await vi.advanceTimersByTimeAsync(250);

    expect(
      screen.getByText('traffic gets out without the tunnel'),
    ).toBeTruthy();
    expect(litBars()).toBe(4);
  });

  test('logged out: shows Log in and stops polling', async () => {
    answerWith(204);
    await fireEvent.click(screen.getByRole('button', { name: 'Log out' }));
    await vi.advanceTimersByTimeAsync(5000);

    expect(screen.getByRole('heading').textContent).toBe('Log in');
    expect(litBars()).toBe(0);
    expect(fetch).toHaveBeenCalledTimes(3);
  });
});

describe('logged out while VPN test answers', () => {
  test.each([
    [200, finishedStatus],
    [
      200,
      failedStatus('start_gluetun', 'start_unit', 'no_connection', {
        type: 'not_running',
        unit: 'jacktv-vpn',
      }),
    ],
    [401, null],
  ])('answer %i with $1.status: shows Log in', async (status, body) => {
    history.replaceState(null, '', '/');
    vi.useFakeTimers();
    try {
      answerWith(200, { name: 'ada', admin: true });
      answerWith(200, runningStatus('check_address', 'request_through_vpn'));
      render(Setup);
      await vi.advanceTimersByTimeAsync(0);
      const logout = Promise.withResolvers<Response>();
      fetch.mockReturnValueOnce(logout.promise);
      await fireEvent.click(screen.getByRole('button', { name: 'Log out' }));

      answerWith(status, body);
      await vi.advanceTimersByTimeAsync(250);
      logout.resolve(new Response(null, { status: 204 }));
      await vi.advanceTimersByTimeAsync(5000);

      expect(screen.getByRole('heading').textContent).toBe('Log in');
      expect(litBars()).toBe(0);
      expect(fetch).toHaveBeenCalledTimes(4);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('logged out while VPN file is saved', () => {
  async function startBoth() {
    history.replaceState(null, '', '/');
    answerWith(200, { name: 'ada', admin: true });
    answerWith(404);
    render(Setup);
    const input = await screen.findByLabelText(
      'Drop or choose a WireGuard file',
    );
    const save = Promise.withResolvers<Response>();
    const logout = Promise.withResolvers<Response>();

    fetch.mockReturnValueOnce(save.promise);
    await fireEvent.change(input, {
      target: { files: [new File([''], 'wg.conf')] },
    });
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(3));
    fetch.mockReturnValueOnce(logout.promise);
    await fireEvent.click(screen.getByRole('button', { name: 'Log out' }));

    return {
      answerSave: (status: number) =>
        save.resolve(new Response(null, { status })),
      answerLogout: () => logout.resolve(new Response(null, { status: 204 })),
    };
  }

  test.each([204, 401, 500])(
    'save answers %i last: shows Log in',
    async (status) => {
      const { answerSave, answerLogout } = await startBoth();
      answerLogout();
      await screen.findByRole('heading', { name: 'Log in' });

      answerSave(status);
      await new Promise((done) => setTimeout(done));

      expect(screen.getByRole('heading').textContent).toBe('Log in');
      expect(litBars()).toBe(0);
    },
  );

  test('save answers first: shows Log in', async () => {
    const { answerSave, answerLogout } = await startBoth();
    answerWith(200, runningStatus('start_gluetun', 'start_unit'));
    answerSave(204);
    await screen.findByText('systemctl start jacktv-vpn');
    expect(
      screen.getByRole<HTMLButtonElement>('button', { name: 'Log out' })
        .disabled,
    ).toBe(true);

    answerLogout();

    await screen.findByRole('heading', { name: 'Log in' });
    expect(litBars()).toBe(0);
  });
});

describe('new link in open page', () => {
  test('reloads page', async () => {
    answerWith(404);
    render(Setup);
    await screen.findByText('Invalid link');
    const reload = vi.fn();
    vi.stubGlobal('location', { reload });

    await fireEvent(window, new HashChangeEvent('hashchange'));

    expect(reload).toHaveBeenCalledOnce();
  });
});

describe('check running', () => {
  test('shows nothing', async () => {
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    render(Setup);

    expect(document.body.textContent.trim()).toBe('');
    expect(screen.queryByLabelText('Name')).toBeNull();

    resolve(new Response(null, { status: 204 }));

    expect(await screen.findByLabelText('Name')).toBeTruthy();
  });
});

describe('valid link', () => {
  test('shows form', async () => {
    const { name, password, button } = await showForm();

    expect(screen.getByRole('heading').textContent).toBe('Create your account');
    expect(name.autocomplete).toBe('username');
    expect(name.getAttribute('autocapitalize')).toBe('none');
    expect(name.getAttribute('spellcheck')).toBe('false');
    expect(password.autocomplete).toBe('new-password');
    expect(password.type).toBe('password');
    expect(button.textContent.trim()).toBe('Create account');
    expect(document.querySelectorAll('[aria-invalid], p').length).toBe(0);
    expect(litBars()).toBe(0);
  });
});

describe('invalid link', () => {
  test('shows Invalid link', async () => {
    answerWith(404);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Invalid link',
    );
    expect(
      screen.getByText('This link was already used or is incomplete.'),
    ).toBeTruthy();
    expect(screen.queryByLabelText('Name')).toBeNull();
  });
});

describe('check fails', () => {
  test('error 500: shows Server error', async () => {
    answerWith(500);
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Server error',
    );
    expect(screen.getByText('POST /api/links/check returned 500')).toBeTruthy();
  });

  test('server gone: shows Server unreachable', async () => {
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    render(Setup);

    expect((await screen.findByRole('heading')).textContent).toBe(
      'Server unreachable',
    );
    expect(
      screen.getByText('POST /api/links/check got no answer'),
    ).toBeTruthy();
  });
});

describe('button pressed', () => {
  test('posts code, name and password', async () => {
    const { name, password, button } = await showForm();
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await fireEvent.input(name, { target: { value: 'ada' } });
    await fireEvent.input(password, { target: { value: ' with spaces ' } });
    await fireEvent.click(button);

    expect(fetch.mock.lastCall).toEqual([
      '/api/accounts',
      {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: '{"code":"code","name":"ada","password":" with spaces "}',
      },
    ]);
    expect(button.disabled).toBe(true);

    resolve(Response.json({ wrong: ['name'] }, { status: 422 }));

    await waitFor(() => expect(button.disabled).toBe(false));
  });

  test('twice: posts once', async () => {
    const { button } = await showForm();
    fetch.mockClear();
    fetch.mockReturnValue(new Promise(() => {}));
    await fireEvent.click(button);
    await fireEvent.click(button);

    expect(fetch).toHaveBeenCalledOnce();
  });

  test('other field wrong: replaces old error', async () => {
    const { name, password, button } = await showForm();
    answerWith(422, { wrong: ['password'] });
    await fireEvent.click(button);
    await screen.findByText('Enter at least 12 characters');

    answerWith(409);
    await fireEvent.click(button);

    await screen.findByText('Already taken');
    expect(password.hasAttribute('aria-invalid')).toBe(false);
    expect(document.querySelectorAll('p').length).toBe(1);
  });

  test.each([
    ['no JSON', null],
    ['no fields', {}],
    ['an unknown field', { wrong: ['code'] }],
  ])('error 422 with %s: shows Server error', async (_, body) => {
    const { button } = await showForm();
    answerWith(422, body);
    await fireEvent.click(button);

    expect(await screen.findByText('Server error')).toBeTruthy();
    expect(screen.getByText('POST /api/accounts returned 422')).toBeTruthy();
  });

  test('server gone: shows Server unreachable', async () => {
    const { button } = await showForm();
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await fireEvent.click(button);

    expect(await screen.findByText('Server unreachable')).toBeTruthy();
    expect(screen.getByText('POST /api/accounts got no answer')).toBeTruthy();
  });

  test('account created: shows Add your VPN', async () => {
    const { button } = await showForm();
    answerWith(201);
    answerWith(200, { name: 'ada', admin: true });
    answerWith(404);
    await fireEvent.click(button);

    expect(await screen.findByText('Add your VPN')).toBeTruthy();
    expect(screen.queryByLabelText('Name')).toBeNull();
    expect(litBars()).toBe(1);
  });

  test('account created without session: shows Login failed', async () => {
    const { button } = await showForm();
    answerWith(201);
    answerWith(401);
    await fireEvent.click(button);

    expect(await screen.findByText('Login failed')).toBeTruthy();
    expect(
      screen.getByText('The browser didn’t save the session cookie.'),
    ).toBeTruthy();
    expect(screen.queryByLabelText('Name')).toBeNull();
    expect(litBars()).toBe(0);
  });

  test('both fields wrong: shows both errors', async () => {
    const { name, password, button } = await showForm();
    answerWith(422, { wrong: ['name', 'password'] });
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
    expectError(name, 'Enter a name');
    expectError(password, 'Enter at least 12 characters');
  });

  test('only password wrong: focuses Password', async () => {
    const { name, password, button } = await showForm();
    answerWith(422, { wrong: ['password'] });
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(password));
    expectError(password, 'Enter at least 12 characters');
    expect(name.hasAttribute('aria-invalid')).toBe(false);
    expect(name.hasAttribute('aria-describedby')).toBe(false);
  });

  test('name taken: shows Already taken', async () => {
    const { name, password, button } = await showForm();
    await fireEvent.input(name, { target: { value: 'ada' } });
    await fireEvent.input(password, { target: { value: 'long password' } });
    answerWith(409);
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
    expectError(name, 'Already taken');
    expect(name.value).toBe('ada');
    expect(password.value).toBe('long password');
  });

  test('link used meanwhile: shows Invalid link', async () => {
    const { button } = await showForm();
    answerWith(404);
    await fireEvent.click(button);

    expect(await screen.findByText('Invalid link')).toBeTruthy();
    expect(screen.queryByLabelText('Name')).toBeNull();
  });

  test('error 500: shows Server error', async () => {
    const { button } = await showForm();
    answerWith(500);
    await fireEvent.click(button);

    expect(await screen.findByText('Server error')).toBeTruthy();
    expect(screen.getByText('POST /api/accounts returned 500')).toBeTruthy();
  });
});
