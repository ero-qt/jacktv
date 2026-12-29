const accountFields = ['name', 'password'] as const;
export type AccountField = (typeof accountFields)[number];

/** Error of the whole form, with the field that gets the focus. */
export interface FormError {
  text: string;
  focus: AccountField;
}

export type CreateResult =
  'created' | 'invalid_link' | 'name_taken' | { wrong: AccountField[] };

export interface Account {
  name: string;
  admin: boolean;
}

export class RequestFailure extends Error {
  constructor(
    readonly title: string,
    readonly detail: string,
  ) {
    super(detail);
  }
}

export async function checkLink(code: string): Promise<boolean> {
  const request = 'POST /api/links/check';
  const response = await send(request, { code });

  switch (response.status) {
    case 204:
      return true;
    case 404:
      return false;
    default:
      throw serverError(request, response);
  }
}

export async function createAccount(
  code: string,
  name: string,
  password: string,
): Promise<CreateResult> {
  const request = 'POST /api/accounts';
  const response = await send(request, { code, name, password });

  switch (response.status) {
    case 201:
      return 'created';
    case 404:
      return 'invalid_link';
    case 409:
      return 'name_taken';
    case 422: {
      const answer = await response.json().catch(() => null);
      if (!hasWrongFields(answer)) {
        throw serverError(request, response);
      }
      return answer;
    }
    default:
      throw serverError(request, response);
  }
}

export async function logIn(name: string, password: string): Promise<boolean> {
  const request = 'POST /api/login';
  const response = await send(request, { name, password });

  switch (response.status) {
    case 204:
      return true;
    case 401:
      return false;
    default:
      throw serverError(request, response);
  }
}

export async function logOut(): Promise<void> {
  const request = 'POST /api/logout';
  const response = await send(request);

  if (response.status !== 204) {
    throw serverError(request, response);
  }
}

/** Reads the logged-in account. Returns `null` if nobody is logged in. */
export async function readAccount(): Promise<Account | null> {
  const request = 'GET /api/me';
  const response = await send(request);

  switch (response.status) {
    case 200: {
      const account = await response.json().catch(() => null);
      if (!isAccount(account)) {
        throw serverError(request, response);
      }
      return account;
    }
    case 401:
      return null;
    default:
      throw serverError(request, response);
  }
}

function isAccount(answer: any): answer is Account {
  return typeof answer?.name === 'string' && typeof answer.admin === 'boolean';
}

function hasWrongFields(answer: any): answer is { wrong: AccountField[] } {
  return (
    Array.isArray(answer?.wrong) &&
    answer.wrong.length > 0 &&
    answer.wrong.every((field: AccountField) => accountFields.includes(field))
  );
}

async function send(request: string, body?: object): Promise<Response> {
  const [method, address] = request.split(' ');

  try {
    return await fetch(address, {
      method,
      ...(body && {
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      }),
    });
  } catch {
    throw new RequestFailure('Server unreachable', `${request} got no answer`);
  }
}

function serverError(request: string, response: Response): RequestFailure {
  return new RequestFailure(
    'Server error',
    `${request} returned ${response.status}`,
  );
}
