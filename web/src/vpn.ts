import { send, serverError } from './request';

const vpnKeys = ['PrivateKey', 'Address', 'PublicKey', 'Endpoint'] as const;
export type VpnKey = (typeof vpnKeys)[number];

export type FindResult = 'saved' | 'not_saved' | 'logged_out';
export type SaveResult =
  'saved' | 'logged_out' | 'too_large' | { missing: VpnKey[] };

export async function findVpnFile(): Promise<FindResult> {
  const request = 'GET /api/vpn/file';
  const response = await send(request);

  switch (response.status) {
    case 204:
      return 'saved';
    case 401:
      return 'logged_out';
    case 404:
      return 'not_saved';
    default:
      throw serverError(request, response);
  }
}

export async function saveVpnFile(content: ArrayBuffer): Promise<SaveResult> {
  const request = 'PUT /api/vpn/file';
  const response = await send(request, { type: 'text/plain', body: content });

  switch (response.status) {
    case 204:
      return 'saved';
    case 401:
      return 'logged_out';
    case 413:
      return 'too_large';
    case 422: {
      const answer = await response.json().catch(() => null);
      if (!hasMissingKeys(answer)) {
        throw serverError(request, response);
      }
      return answer;
    }
    default:
      throw serverError(request, response);
  }
}

function hasMissingKeys(answer: any): answer is { missing: VpnKey[] } {
  return (
    Array.isArray(answer?.missing) &&
    answer.missing.length > 0 &&
    answer.missing.every((key: VpnKey) => vpnKeys.includes(key))
  );
}
