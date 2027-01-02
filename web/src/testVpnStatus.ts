import { type Cause, stepNames, type VpnStatus } from './vpn';

type Step = VpnStatus['steps'][number];

function createStatus(
  current: number,
  currentStep: Omit<Step, 'name'>,
): VpnStatus {
  return {
    status: 'running',
    finished_before: false,
    file_name: null,
    server: 'nl1.example.com',
    public_ip: '203.0.113.5',
    vpn_address: current > 1 ? '198.51.100.7' : null,
    steps: stepNames.map((name, index) => {
      if (index === current) {
        return { name, ...currentStep };
      }
      return index < current
        ? { name, state: 'done', action: null, milliseconds: 1240 }
        : { name, state: 'waiting', action: null, milliseconds: 0 };
    }),
  };
}

export function runningStatus(
  name: Step['name'],
  action: Step['action'],
  milliseconds = 0,
): VpnStatus {
  return createStatus(stepNames.indexOf(name), {
    state: 'running',
    action,
    milliseconds,
  });
}

export function failedStatus(
  name: Step['name'],
  action: Step['action'],
  reason: VpnStatus['reason'],
  cause?: Cause,
  nextTrySeconds: number | null = null,
): VpnStatus {
  const status = createStatus(stepNames.indexOf(name), {
    state: 'failed',
    action,
    milliseconds: 500,
  });

  return {
    ...status,
    status: 'failed',
    // only such a run repeats by itself
    finished_before: nextTrySeconds !== null,
    reason,
    cause,
    next_try_seconds: nextTrySeconds,
  };
}

export const finishedStatus: VpnStatus = {
  ...createStatus(stepNames.length, {
    state: 'done',
    action: null,
    milliseconds: 0,
  }),
  status: 'finished',
  finished_before: true,
};
