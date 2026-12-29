const accountFields = ['name', 'password'] as const;
export type AccountField = (typeof accountFields)[number];

export type CreateResult =
  'created' | 'invalid_link' | 'name_taken' | { wrong: AccountField[] };

export class RequestFailure extends Error {
  constructor(
    readonly title: string,
    readonly detail: string,
  ) {
    super(detail);
  }
}

export async function checkLink(code: string): Promise<boolean> {
  const address = '/api/links/check';
  const response = await post(address, { code });

  switch (response.status) {
    case 204:
      return true;
    case 404:
      return false;
    default:
      throw serverError(address, response);
  }
}

export async function createAccount(
  code: string,
  name: string,
  password: string,
): Promise<CreateResult> {
  const address = '/api/accounts';
  const response = await post(address, { code, name, password });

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
        throw serverError(address, response);
      }
      return answer;
    }
    default:
      throw serverError(address, response);
  }
}

function hasWrongFields(answer: any): answer is { wrong: AccountField[] } {
  return (
    Array.isArray(answer?.wrong) &&
    answer.wrong.length > 0 &&
    answer.wrong.every((field: AccountField) => accountFields.includes(field))
  );
}

async function post(address: string, body: object): Promise<Response> {
  try {
    return await fetch(address, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    });
  } catch {
    throw new RequestFailure(
      'Server unreachable',
      `POST ${address} got no answer`,
    );
  }
}

function serverError(address: string, response: Response): RequestFailure {
  return new RequestFailure(
    'Server error',
    `POST ${address} returned ${response.status}`,
  );
}
