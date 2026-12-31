import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import LoginForm from './LoginForm.svelte';

const fetch = vi.fn<typeof globalThis.fetch>();
const onloggedin = vi.fn();
const onfailed = vi.fn();

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal('fetch', fetch);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function answerWith(status: number, headers?: HeadersInit) {
  fetch.mockResolvedValueOnce(new Response(null, { status, headers }));
}

function showForm() {
  render(LoginForm, { onloggedin, onfailed });

  return {
    name: screen.getByLabelText<HTMLInputElement>('Name'),
    password: screen.getByLabelText<HTMLInputElement>('Password'),
    button: screen.getByRole<HTMLButtonElement>('button'),
  };
}

async function showFilledForm() {
  const form = showForm();
  await fireEvent.input(form.name, { target: { value: 'Ada ' } });
  await fireEvent.input(form.password, { target: { value: ' secret ' } });
  return form;
}

function expectNoise(button: HTMLButtonElement, shown: boolean) {
  expect(button.querySelector('canvas') !== null).toBe(shown);
  expect(button.getAttribute('aria-busy')).toBe(String(shown));
}

function expectError(input: HTMLInputElement, text: string) {
  const error = screen.getByText(text);

  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(error.id).toBeTruthy();
  expect(input.getAttribute('aria-describedby')).toBe(error.id);
}

describe('button not pressed', () => {
  test('shows form without errors', () => {
    const { name, password, button } = showForm();

    expect(screen.getByRole('heading').textContent).toBe('Log in');
    expect(button.textContent.trim()).toBe('Log in');
    expect(name.autocomplete).toBe('username');
    expect(name.getAttribute('autocapitalize')).toBe('none');
    expect(name.getAttribute('spellcheck')).toBe('false');
    expect(password.autocomplete).toBe('current-password');
    expect(password.type).toBe('password');
    expect(document.querySelectorAll('[aria-invalid], p').length).toBe(0);
    expectNoise(button, false);
  });
});

describe('button pressed', () => {
  test('login running: shows noise and keeps Log in', async () => {
    const { button } = await showFilledForm();
    fetch.mockReturnValueOnce(new Promise(() => {}));
    await fireEvent.click(button);

    expectNoise(button, true);
    expect(button.textContent.trim()).toBe('Log in');
  });

  test.each([
    ['right', () => Promise.resolve(new Response(null, { status: 204 }))],
    ['wrong', () => Promise.resolve(new Response(null, { status: 401 }))],
    ['server gone', () => Promise.reject(new TypeError('Failed to fetch'))],
  ])('%s: removes noise', async (_, answer) => {
    const { button } = await showFilledForm();
    const { promise, resolve } = Promise.withResolvers<void>();
    fetch.mockReturnValueOnce(promise.then(answer));
    await fireEvent.click(button);
    expectNoise(button, true);

    resolve();

    await waitFor(() => expectNoise(button, false));
  });

  test('posts name and password', async () => {
    const { button } = await showFilledForm();
    const { promise, resolve } = Promise.withResolvers<Response>();
    fetch.mockReturnValueOnce(promise);
    await fireEvent.click(button);
    await fireEvent.click(button);

    expect(fetch.mock.calls).toEqual([
      [
        '/api/login',
        {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: '{"name":"Ada ","password":" secret "}',
        },
      ],
    ]);
    expect(button.disabled).toBe(true);
    expect(onloggedin).not.toHaveBeenCalled();

    resolve(new Response(null, { status: 204 }));

    await waitFor(() => expect(onloggedin).toHaveBeenCalledOnce());
  });

  test('wrong: shows Wrong name or password', async () => {
    const { name, password, button } = await showFilledForm();
    answerWith(401);
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(password));
    expectError(name, 'Wrong name or password');
    expectError(password, 'Wrong name or password');
    expect(name.value).toBe('Ada ');
    expect(password.value).toBe('');
    expect(document.querySelectorAll('p').length).toBe(1);
    expect(button.disabled).toBe(false);
    expect(onloggedin).not.toHaveBeenCalled();
  });

  test('wrong twice: shows 1 error', async () => {
    const { password, button } = await showFilledForm();
    for (let attempt = 0; attempt < 2; attempt++) {
      button.focus();
      await fireEvent.input(password, { target: { value: 'secret' } });
      answerWith(401);
      await fireEvent.click(button);

      await waitFor(() => expect(document.activeElement).toBe(password));
    }

    expectError(password, 'Wrong name or password');
    expect(document.querySelectorAll('p').length).toBe(1);
    expect(fetch).toHaveBeenCalledTimes(2);
  });

  test.each(['Name', 'Password'])(
    'wrong, then %s typed: removes error from both boxes',
    async (label) => {
      const { button } = await showFilledForm();
      answerWith(401);
      await fireEvent.click(button);
      await screen.findByText('Wrong name or password');

      await fireEvent.input(screen.getByLabelText(label), {
        target: { value: 'a' },
      });

      expect(document.querySelectorAll('[aria-invalid], p').length).toBe(0);
    },
  );

  test('wrong, then empty: replaces old error', async () => {
    const { name, password, button } = await showFilledForm();
    answerWith(401);
    await fireEvent.click(button);
    await screen.findByText('Wrong name or password');

    await fireEvent.click(button);

    await waitFor(() => expectError(password, 'Enter a password'));
    expect(name.hasAttribute('aria-invalid')).toBe(false);
    expect(document.querySelectorAll('p').length).toBe(1);
  });

  test('empty fields: shows both errors', async () => {
    const { name, password, button } = showForm();
    await fireEvent.input(name, { target: { value: '  ' } });
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
    expectError(name, 'Enter a name');
    expectError(password, 'Enter a password');
    expect(fetch).not.toHaveBeenCalled();
  });

  test('empty fields, then name typed: only keeps Password error', async () => {
    const { name, password, button } = showForm();
    await fireEvent.click(button);
    await screen.findByText('Enter a name');

    await fireEvent.input(name, { target: { value: 'a' } });

    expect(screen.queryByText('Enter a name')).toBeNull();
    expect(name.hasAttribute('aria-invalid')).toBe(false);
    expectError(password, 'Enter a password');
  });

  test('only spaces in Password: posts them', async () => {
    const { name, password, button } = showForm();
    await fireEvent.input(name, { target: { value: 'ada' } });
    await fireEvent.input(password, { target: { value: '  ' } });
    answerWith(401);
    await fireEvent.click(button);

    expect(fetch).toHaveBeenCalledOnce();
  });

  test.each([
    ['1', 'Try again in 1 min'],
    ['60', 'Try again in 1 min'],
    ['61', 'Try again in 2 min'],
    ['900', 'Try again in 15 min'],
    [undefined, 'Try again later'],
    ['', 'Try again later'],
    ['0', 'Try again later'],
    ['-5', 'Try again later'],
    ['Infinity', 'Try again later'],
    ['1e999', 'Try again later'],
    ['Wed, 30 Dec 2026 12:00:00 GMT', 'Try again later'],
  ])('blocked, Retry-After %s: shows %s', async (retryAfter, text) => {
    const { name, password, button } = await showFilledForm();
    answerWith(
      429,
      retryAfter === undefined ? {} : { 'Retry-After': retryAfter },
    );
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(password));
    const error = screen.getByText(text);
    expect(password.getAttribute('aria-describedby')).toBe(error.id);
    expect(password.labels![0].parentElement).toBe(error.parentElement);
    expect(document.querySelectorAll('[aria-invalid]').length).toBe(0);
    expect(document.querySelectorAll('p').length).toBe(1);
    expect(name.value).toBe('Ada ');
    expect(password.value).toBe(' secret ');
    expect(button.disabled).toBe(false);
    expect(onloggedin).not.toHaveBeenCalled();
    expect(onfailed).not.toHaveBeenCalled();
  });

  test('wrong, then blocked: removes red from both boxes', async () => {
    const { password, button } = await showFilledForm();
    answerWith(401);
    await fireEvent.click(button);
    await screen.findByText('Wrong name or password');

    await fireEvent.input(password, { target: { value: 'secret' } });
    answerWith(429, { 'Retry-After': '700' });
    await fireEvent.click(button);

    await screen.findByText('Try again in 12 min');
    expect(document.querySelectorAll('[aria-invalid]').length).toBe(0);
    expect(document.querySelectorAll('p').length).toBe(1);
  });

  test.each(['Name', 'Password'])(
    'blocked, then %s typed: removes error',
    async (label) => {
      const { button } = await showFilledForm();
      answerWith(429, { 'Retry-After': '700' });
      await fireEvent.click(button);
      await screen.findByText('Try again in 12 min');

      await fireEvent.input(screen.getByLabelText(label), {
        target: { value: 'a' },
      });

      expect(document.querySelectorAll('[aria-describedby], p').length).toBe(0);
    },
  );

  test('blocked, then empty: only turns Password red', async () => {
    const { name, password, button } = await showFilledForm();
    answerWith(429, { 'Retry-After': '700' });
    await fireEvent.click(button);
    await screen.findByText('Try again in 12 min');

    await fireEvent.input(password, { target: { value: '' } });
    await fireEvent.click(button);

    await waitFor(() => expectError(password, 'Enter a password'));
    expect(name.hasAttribute('aria-invalid')).toBe(false);
    expect(document.querySelectorAll('p').length).toBe(1);
    expect(fetch).toHaveBeenCalledOnce();
  });

  test('blocked, then pressed again: logs in with kept password', async () => {
    const { button } = await showFilledForm();
    answerWith(429, { 'Retry-After': '1' });
    await fireEvent.click(button);
    await screen.findByText('Try again in 1 min');

    answerWith(204);
    await fireEvent.click(button);

    await waitFor(() => expect(onloggedin).toHaveBeenCalledOnce());
    expect(fetch.mock.lastCall?.[1]?.body).toBe(
      '{"name":"Ada ","password":" secret "}',
    );
    expect(document.querySelectorAll('[aria-invalid], p').length).toBe(0);
  });

  test('error 500: reports Server error', async () => {
    const { button } = await showFilledForm();
    answerWith(500);
    await fireEvent.click(button);

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server error',
        detail: 'POST /api/login returned 500',
      }),
    );
  });

  test('server gone: reports Server unreachable', async () => {
    const { button } = await showFilledForm();
    fetch.mockRejectedValueOnce(new TypeError('Failed to fetch'));
    await fireEvent.click(button);

    await waitFor(() =>
      expect(onfailed.mock.lastCall?.[0]).toMatchObject({
        title: 'Server unreachable',
        detail: 'POST /api/login got no answer',
      }),
    );
  });
});
