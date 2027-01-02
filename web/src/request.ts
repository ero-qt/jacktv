export class RequestFailure extends Error {
  constructor(
    readonly title: string,
    readonly detail: string,
  ) {
    super(detail);
  }
}

export interface RequestContent {
  type: string;
  body: BodyInit;
  query?: string;
}

export async function send(
  request: string,
  content?: RequestContent,
): Promise<Response> {
  const [method, address] = request.split(' ');

  try {
    return await fetch(
      content?.query ? `${address}?${content.query}` : address,
      {
        method,
        ...(content && {
          headers: { 'Content-Type': content.type },
          body: content.body,
        }),
      },
    );
  } catch {
    throw new RequestFailure('Server unreachable', `${request} got no answer`);
  }
}

export function serverError(
  request: string,
  response: Response,
): RequestFailure {
  return new RequestFailure(
    'Server error',
    `${request} returned ${response.status}`,
  );
}
