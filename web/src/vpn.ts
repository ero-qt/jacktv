import { send, serverError } from './request';

const vpnKeys = ['PrivateKey', 'Address', 'PublicKey', 'Endpoint'] as const;
export type VpnKey = (typeof vpnKeys)[number];

export const stepNames = [
  'start_gluetun',
  'check_address',
  'check_kill_switch',
  'start_jackett',
  'start_jackui',
] as const;
const runStates = ['running', 'finished', 'failed'] as const;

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
  start_jackett: () => 'systemctl start jacktv-jackett',
  start_postgres: () => 'systemctl start jacktv-postgres',
  start_jackui: () => 'systemctl start jacktv-jackui',
  request_health: () => 'GET 127.0.0.1:8989/healthz',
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
  start_jackett: {
    title: 'Start Jackett',
    subject: 'Jackett',
    result: () => 'search runs',
  },
  start_jackui: {
    title: 'Start JackUI',
    subject: 'JackUI',
    result: () => 'player and database run',
  },
};

const failureTexts = {
  no_connection: failedActionText,
  address_not_hidden: ({ public_ip }: VpnStatus) =>
    `the VPN doesn’t hide ${public_ip}`,
  kill_switch_failed: () => 'traffic gets out without the tunnel',
  server_not_found: ({ server }: VpnStatus) => `can’t find ${server}`,
  no_public_ip: () => 'JACKTV_PUBLIC_IP isn’t an IPv4 address',
  internal: () => 'server error',
  app_not_started: failedActionText,
};

export interface VpnStep {
  name: (typeof stepNames)[number];
  state: 'waiting' | 'running' | 'done' | 'failed';
  action: keyof typeof actionTexts | null;
  milliseconds: number;
}

export interface VpnStatus {
  status: (typeof runStates)[number];
  /** Only for a failed run. */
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
export type StartResult = 'started' | 'logged_out';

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

/** Returns the result of a finished step or the current or failed action of any other step. */
export function stepDetail(status: VpnStatus, step: VpnStep): string {
  if (step.state === 'done') {
    return stepTexts[step.name].result(status);
  }
  return hasFailed(status, step)
    ? failedActionText(status, step)
    : actionText(status, step);
}

/** Returns whether the run ended at this step. A run goes on for a moment after a step fails. */
export function hasFailed({ status }: VpnStatus, { state }: VpnStep): boolean {
  return status === 'failed' && state === 'failed';
}

/** Returns whether the VPN test passed and an app didn't start. */
export function appFailed({ reason }: VpnStatus): boolean {
  return reason === 'app_not_started';
}

/** Returns the reason of a failed run, `undefined` for any other run. */
export function failureText(status: VpnStatus): string | undefined {
  const step = status.steps.find(({ state }) => state === 'failed');

  return (
    step &&
    status.reason &&
    `${stepTexts[step.name].subject}: ${failureTexts[status.reason](status, step)}`
  );
}

/** Counts the saved file and the finished steps, up to 6. Returns 0 for a failed VPN test because it needs a new file. */
export function countSuccesses(status: VpnStatus): number {
  if (status.status === 'failed' && !appFailed(status)) {
    return 0;
  }

  return 1 + status.steps.filter(({ state }) => state === 'done').length;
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

/** Runs the whole VPN test again before the apps start. */
export async function startApps(): Promise<StartResult> {
  const request = 'POST /api/apps/start';
  const response = await send(request);

  switch (response.status) {
    case 204:
      return 'started';
    case 401:
      return 'logged_out';
    default:
      throw serverError(request, response);
  }
}

function actionText(status: VpnStatus, { action }: VpnStep): string {
  return action ? actionTexts[action](status) : '';
}

function failedActionText(status: VpnStatus, step: VpnStep): string {
  return `${actionText(status, step)} failed`;
}

function isVpnStatus(answer: any): answer is VpnStatus {
  const { status, reason, steps } = answer ?? {};

  return (
    runStates.includes(status) &&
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
