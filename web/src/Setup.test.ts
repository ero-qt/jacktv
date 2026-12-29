import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';

import Setup from './Setup.svelte';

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
    expect(password.autocomplete).toBe('new-password');
    expect(password.type).toBe('password');
    expect(button.textContent.trim()).toBe('Create account');
    expect(document.querySelectorAll('[aria-invalid], p').length).toBe(0);
    expect(litBars()).toBe(0);
  });
});

describe('invalid link', () => {
  test.each(['/#used', '/'])('%s: shows Invalid link', async (address) => {
    history.replaceState(null, '', address);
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
    await waitFor(() => expect(document.activeElement).toBe(password));

    answerWith(409);
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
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

  test('account created: shows Account created', async () => {
    const { button } = await showForm();
    answerWith(201);
    await fireEvent.click(button);

    expect(await screen.findByText('Account created')).toBeTruthy();
    expect(document.body.textContent.trim()).toBe('Account created');
    expect(screen.queryByLabelText('Name')).toBeNull();
    expect(litBars()).toBe(1);
  });

  test('both fields wrong: shows errors under them', async () => {
    const { name, password, button } = await showForm();
    answerWith(422, { wrong: ['name', 'password'] });
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
    expectError(name, 'Name is missing');
    expectError(password, 'Password needs at least 12 characters');
  });

  test('only password wrong: focuses Password', async () => {
    const { name, password, button } = await showForm();
    answerWith(422, { wrong: ['password'] });
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(password));
    expectError(password, 'Password needs at least 12 characters');
    expect(name.hasAttribute('aria-invalid')).toBe(false);
    expect(name.hasAttribute('aria-describedby')).toBe(false);
  });

  test('name taken: shows Name is already taken', async () => {
    const { name, password, button } = await showForm();
    await fireEvent.input(name, { target: { value: 'ada' } });
    await fireEvent.input(password, { target: { value: 'long password' } });
    answerWith(409);
    await fireEvent.click(button);

    await waitFor(() => expect(document.activeElement).toBe(name));
    expectError(name, 'Name is already taken');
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
