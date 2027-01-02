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

// addresses of the requests, all other actions send theirs to Gluetun's control server
const requestTargets: Partial<Record<ActionName, string>> = {
  request_through_vpn: '/whoami',
  request_without_tunnel: '/whoami',
  request_health: '/healthz',
};

const causeTexts: {
  [Type in Cause['type']]: (
    cause: Extract<Cause, { type: Type }>,
    status: VpnStatus,
    step: VpnStep,
  ) => string;
} = {
  exit_code: ({ unit, code }) => `${unit}: exit code ${code}`,
  signal: ({ unit, signal }) => `${unit}: signal ${signal}`,
  start_limit: ({ unit }) => `${unit}: start limit hit`,
  start_timeout: ({ unit, seconds }) => {
    // systemd doesn't wait for JackUI's health check
    const state = unit === 'jacktv-jackui' ? 'started' : 'healthy';
    return seconds === null
      ? `${unit}: not ${state} in time`
      : `${unit}: not ${state} after ${seconds} s`;
  },
  unit_result: ({ unit, result }) => `${unit}: result ${result}`,
  not_running: ({ unit }) => `${unit}: not running`,
  not_allowed: (_, status, step) =>
    `${actionText(status, step)}: denied by polkit`,
  systemctl: ({ error }) => `systemctl: ${error}`,
  http_status: (cause, _, step) =>
    requestText(step, `status ${cause.status}`, cause.seconds),
  no_answer: ({ seconds }, _, step) => requestText(step, 'no answer', seconds),
  connection_refused: ({ seconds }, _, step) =>
    requestText(step, 'connection refused', seconds),
  connection_failed: ({ error, seconds }, _, step) =>
    requestText(step, error, seconds),
  invalid_answer: ({ seconds }, _, step) =>
    requestText(
      step,
      requestTarget(step) === '/whoami'
        ? 'answer isn’t an IPv4 address'
        : 'invalid answer',
      seconds,
    ),
  tunnel_status: ({ status }) => `tunnel status ${status}`,
  file: ({ operation, file, error }) => `can’t ${operation} ${file}: ${error}`,
  no_api_key: ({ file }) => `no API key in ${file}`,
};

const failureTexts = {
  no_connection: causeText,
  address_not_hidden: ({ public_ip }: VpnStatus) =>
    `the VPN doesn’t hide ${public_ip}`,
  kill_switch_failed: () => 'traffic gets out without the tunnel',
  server_not_found: ({ server }: VpnStatus) => `can’t find ${server}`,
  no_public_ip: () => 'JACKTV_PUBLIC_IP isn’t an IPv4 address',
  internal: causeText,
  app_not_started: causeText,
};

type ActionName = keyof typeof actionTexts;

/** Describes what went wrong during an action, only for some reasons. */
export type Cause =
  | { type: 'exit_code'; unit: string; code: number }
  | { type: 'signal'; unit: string; signal: number }
  | { type: 'start_limit'; unit: string }
  | { type: 'start_timeout'; unit: string; seconds: number | null }
  | { type: 'unit_result'; unit: string; result: string }
  | { type: 'not_running'; unit: string }
  | { type: 'not_allowed' }
  | { type: 'systemctl'; error: string }
  | { type: 'http_status'; status: number; seconds: number | null }
  | { type: 'no_answer'; seconds: number }
  | { type: 'connection_refused'; seconds: number | null }
  | { type: 'connection_failed'; error: string; seconds: number | null }
  | { type: 'invalid_answer'; seconds: number | null }
  | { type: 'tunnel_status'; status: string }
  | { type: 'file'; operation: string; file: string; error: string }
  | { type: 'no_api_key'; file: string };

export interface VpnStep {
  name: (typeof stepNames)[number];
  state: 'waiting' | 'running' | 'done' | 'failed';
  action: ActionName | null;
  milliseconds: number;
}

export interface VpnStatus {
  status: (typeof runStates)[number];
  /** Whether a run with the current WireGuard file has finished before. */
  finished_before: boolean;
  /** Name of the uploaded WireGuard file, `null` for a file without a known name. */
  file_name: string | null;
  /** Only for a failed run. */
  reason?: keyof typeof failureTexts;
  cause?: Cause;
  /** Time until the next run, `null` if the run doesn't repeat by itself. */
  next_try_seconds?: number | null;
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
export type ReportResult = { report: string } | 'outdated' | 'logged_out';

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
  return hasFailed(status, step) && status.reason
    ? failureTexts[status.reason](status, step)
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

export function nextTryText(seconds: number): string {
  // rounds minutes down because `1 min` would otherwise only show for 1 second before `59 s`
  const time =
    seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min`;

  return `Next try in ${time}`;
}

/** Counts the saved file and the finished steps, up to 6. */
export function countSuccesses({ steps }: VpnStatus): number {
  return 1 + steps.filter(({ state }) => state === 'done').length;
}

export async function saveVpnFile(
  name: string,
  content: ArrayBuffer,
): Promise<SaveResult> {
  const request = 'PUT /api/vpn/file';
  const response = await send(request, {
    type: 'text/plain',
    body: content,
    // isn't part of `request` because failures show `request`
    query: `name=${encodeURIComponent(name.toWellFormed())}`,
  });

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

/** Reads the report of the latest run. There is none if a new run has started since then. */
export async function readReport(): Promise<ReportResult> {
  const request = 'GET /api/vpn/report';
  const response = await send(request);

  switch (response.status) {
    case 200: {
      const report = await response.text().catch(() => null);
      if (report === null) {
        throw serverError(request, response);
      }
      return { report };
    }
    case 401:
      return 'logged_out';
    case 404:
      return 'outdated';
    default:
      throw serverError(request, response);
  }
}

function actionText(status: VpnStatus, { action }: VpnStep): string {
  return action ? actionTexts[action](status) : '';
}

function causeText(status: VpnStatus, step: VpnStep): string {
  const { cause } = status;
  if (!cause) {
    return '';
  }

  // TypeScript can't connect the type of the cause with the function for it
  const text = causeTexts[cause.type] as (
    cause: Cause,
    status: VpnStatus,
    step: VpnStep,
  ) => string;
  return text(cause, status, step);
}

function requestTarget({ action }: VpnStep): string {
  return (action && requestTargets[action]) ?? '/v1/vpn/status';
}

function requestText(
  step: VpnStep,
  result: string,
  seconds: number | null,
): string {
  const text = `${requestTarget(step)}: ${result}`;

  return seconds === null ? text : `${text} for ${seconds} s`;
}

function hasCause(reason: string, cause: any): boolean {
  return (
    failureTexts[reason as keyof typeof failureTexts] !== causeText ||
    Object.hasOwn(causeTexts, cause?.type ?? '')
  );
}

function isVpnStatus(answer: any): answer is VpnStatus {
  const {
    status,
    finished_before,
    file_name,
    reason,
    cause,
    next_try_seconds,
    steps,
  } = answer ?? {};

  return (
    runStates.includes(status) &&
    typeof finished_before === 'boolean' &&
    (file_name === null || typeof file_name === 'string') &&
    Array.isArray(steps) &&
    steps.length === stepNames.length &&
    steps.every(
      (step, index) =>
        step?.name === stepNames[index] &&
        (step.action === null || Object.hasOwn(actionTexts, step.action)),
    ) &&
    (status !== 'failed' ||
      (Object.hasOwn(failureTexts, reason) &&
        hasCause(reason, cause) &&
        (next_try_seconds === null || typeof next_try_seconds === 'number') &&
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
