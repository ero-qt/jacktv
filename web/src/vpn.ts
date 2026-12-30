import { send, serverError } from './request';

const vpnKeys = ['PrivateKey', 'Address', 'PublicKey', 'Endpoint'] as const;
export type VpnKey = (typeof vpnKeys)[number];

export const stepNames = [
  'start_gluetun',
  'check_address',
  'check_kill_switch',
] as const;
const testStates = ['running', 'connected', 'failed'] as const;

const actionTexts = {
  look_up_server: ({ server }: VpnStatus) => `look up ${server}`,
  stop_unit: () => 'systemctl stop jacktv-vpn',
  start_unit: () => 'systemctl start jacktv-vpn',
  request_through_vpn: ({ public_ip }: VpnStatus) =>
    `GET ${public_ip}/whoami through the VPN`,
  stop_tunnel: () => 'stop tunnel',
  request_without_tunnel: ({ public_ip }: VpnStatus) =>
    `GET ${public_ip}/whoami without the tunnel`,
  start_tunnel: () => 'start tunnel',
};

const stepTexts = {
  start_gluetun: {
    title: 'Start Gluetun',
    subject: 'Gluetun',
    result: ({ server }: VpnStatus) => `connected to ${server}`,
  },
  check_address: {
    title: 'Check address',
    subject: 'Address',
    result: ({ vpn_address, public_ip }: VpnStatus) =>
      `${vpn_address} instead of ${public_ip}`,
  },
  check_kill_switch: {
    title: 'Check kill switch',
    subject: 'Kill switch',
    result: () => 'blocks traffic without the tunnel',
  },
};

const failureTexts = {
  no_connection: (status: VpnStatus, step: VpnStep) =>
    `${actionText(status, step)} failed`,
  address_not_hidden: ({ public_ip }: VpnStatus) =>
    `the VPN doesn’t hide ${public_ip}`,
  kill_switch_failed: () => 'traffic gets out without the tunnel',
  server_not_found: ({ server }: VpnStatus) => `can’t find ${server}`,
  no_public_ip: () => 'JACKTV_PUBLIC_IP isn’t an IPv4 address',
  internal: () => 'server error',
};

export interface VpnStep {
  name: (typeof stepNames)[number];
  state: 'waiting' | 'running' | 'done' | 'failed';
  action: keyof typeof actionTexts | null;
  milliseconds: number;
}

export interface VpnStatus {
  status: (typeof testStates)[number];
  /** Only for a failed test. */
  reason?: keyof typeof failureTexts;
  /** Name or address of the VPN server. */
  server: string | null;
  public_ip: string | null;
  vpn_address: string | null;
  steps: VpnStep[];
}

export type StatusResult = VpnStatus | 'not_saved' | 'logged_out';
export type SaveResult =
  'saved' | 'logged_out' | 'too_large' | { missing: VpnKey[] };

export async function readVpnStatus(): Promise<StatusResult> {
  const request = 'GET /api/vpn/status';
  const response = await send(request);

  switch (response.status) {
    case 200: {
      const answer = await response.json().catch(() => null);
      if (!isVpnStatus(answer)) {
        throw serverError(request, response);
      }
      return answer;
    }
    case 401:
      return 'logged_out';
    case 404:
      return 'not_saved';
    default:
      throw serverError(request, response);
  }
}

export function stepTitle({ name }: VpnStep): string {
  return stepTexts[name].title;
}

/** Returns the result of a finished step or the current action of a running step. */
export function stepDetail(status: VpnStatus, step: VpnStep): string {
  return step.state === 'done'
    ? stepTexts[step.name].result(status)
    : actionText(status, step);
}

/** Returns the reason of a failed test, `undefined` for any other test. */
export function failureText(status: VpnStatus): string | undefined {
  const step = status.steps.find(({ state }) => state === 'failed');

  return (
    step &&
    status.reason &&
    `${stepTexts[step.name].subject}: ${failureTexts[status.reason](status, step)}`
  );
}

/** Counts the saved file and everything that worked in the VPN test, up to 6. */
export function countSuccesses({ status, steps }: VpnStatus): number {
  if (status === 'failed') {
    return 0;
  }

  return steps.reduce((sum, step) => sum + countStepSuccesses(step), 1);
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

function countStepSuccesses({ name, state, action }: VpnStep): number {
  if (name !== 'check_kill_switch') {
    return state === 'done' ? 1 : 0;
  }
  // counts the blocked request, the started tunnel and the address
  if (state === 'done') {
    return 3;
  }
  if (action === 'request_through_vpn') {
    return 2;
  }
  return action === 'start_tunnel' ? 1 : 0;
}

function actionText(status: VpnStatus, { action }: VpnStep): string {
  return action ? actionTexts[action](status) : '';
}

function isVpnStatus(answer: any): answer is VpnStatus {
  const { status, reason, steps } = answer ?? {};

  return (
    testStates.includes(status) &&
    Array.isArray(steps) &&
    steps.length === stepNames.length &&
    steps.every(
      (step, index) =>
        step?.name === stepNames[index] &&
        (step.action === null || Object.hasOwn(actionTexts, step.action)),
    ) &&
    (status !== 'failed' ||
      (Object.hasOwn(failureTexts, reason) &&
        steps.some(({ state }) => state === 'failed')))
  );
}

function hasMissingKeys(answer: any): answer is { missing: VpnKey[] } {
  return (
    Array.isArray(answer?.missing) &&
    answer.missing.length > 0 &&
    answer.missing.every((key: VpnKey) => vpnKeys.includes(key))
  );
}
