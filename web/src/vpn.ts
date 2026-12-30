import { send, serverError } from './request';

const vpnKeys = ['PrivateKey', 'Address', 'PublicKey', 'Endpoint'] as const;
export type VpnKey = (typeof vpnKeys)[number];

const vpnSteps = ['connecting', 'testing'] as const;
export type VpnStep = (typeof vpnSteps)[number];

const failureTexts = {
  no_connection: 'No connection to the VPN server',
  address_not_hidden: 'The VPN doesn’t hide this server’s address',
  traffic_without_vpn: 'Traffic gets out without the VPN',
  server_not_found: 'Can’t find the VPN server',
  no_public_ip: 'JACKTV_PUBLIC_IP isn’t an IPv4 address',
  internal: 'Server error',
};

export interface VpnFailure {
  reason: keyof typeof failureTexts;
  /** Name of the VPN server, only for `server_not_found`. */
  server?: string;
}

export type StatusResult =
  VpnStep | 'connected' | VpnFailure | 'not_saved' | 'logged_out';
export type SaveResult =
  'saved' | 'logged_out' | 'too_large' | { missing: VpnKey[] };

export async function readVpnStatus(): Promise<StatusResult> {
  const request = 'GET /api/vpn/status';
  const response = await send(request);

  switch (response.status) {
    case 200: {
      const answer = await response.json().catch(() => null);
      if (answer?.status === 'failed' && isVpnFailure(answer)) {
        return answer.reason === 'server_not_found'
          ? { reason: answer.reason, server: answer.server }
          : { reason: answer.reason };
      }
      if (answer?.status !== 'connected' && !isVpnStep(answer?.status)) {
        throw serverError(request, response);
      }
      return answer.status;
    }
    case 401:
      return 'logged_out';
    case 404:
      return 'not_saved';
    default:
      throw serverError(request, response);
  }
}

export function failureText({ reason, server }: VpnFailure): string {
  return [failureTexts[reason], server].filter(Boolean).join(' ');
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

function isVpnStep(status: any): status is VpnStep {
  return vpnSteps.includes(status);
}

function isVpnFailure(answer: any): answer is VpnFailure {
  return (
    Object.hasOwn(failureTexts, answer.reason) &&
    (answer.reason !== 'server_not_found' || typeof answer.server === 'string')
  );
}

function hasMissingKeys(answer: any): answer is { missing: VpnKey[] } {
  return (
    Array.isArray(answer?.missing) &&
    answer.missing.length > 0 &&
    answer.missing.every((key: VpnKey) => vpnKeys.includes(key))
  );
}
