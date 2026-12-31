import { expect, test } from 'vitest';

import { failedStatus } from './testVpnStatus';
import { type Cause, failureText, nextTryText } from './vpn';

const unit = 'jacktv-vpn';

test.each<[Cause, string]>([
  [{ type: 'exit_code', unit, code: 137 }, 'jacktv-vpn: exit code 137'],
  [{ type: 'signal', unit, signal: 9 }, 'jacktv-vpn: signal 9'],
  [{ type: 'start_limit', unit }, 'jacktv-vpn: start limit hit'],
  [
    { type: 'start_timeout', unit, seconds: 90 },
    'jacktv-vpn: not healthy after 90 s',
  ],
  [
    { type: 'start_timeout', unit, seconds: null },
    'jacktv-vpn: not healthy in time',
  ],
  [
    { type: 'start_timeout', unit: 'jacktv-jackui', seconds: 90 },
    'jacktv-jackui: not started after 90 s',
  ],
  [
    { type: 'unit_result', unit, result: 'protocol' },
    'jacktv-vpn: result protocol',
  ],
  [{ type: 'not_running', unit }, 'jacktv-vpn: not running'],
  [{ type: 'not_allowed' }, 'systemctl start jacktv-vpn: denied by polkit'],
  [
    { type: 'systemctl', error: 'No such file or directory (os error 2)' },
    'systemctl: No such file or directory (os error 2)',
  ],
  [
    { type: 'connection_refused', seconds: null },
    '/v1/vpn/status: connection refused',
  ],
  [
    { type: 'connection_failed', error: 'connection reset', seconds: null },
    '/v1/vpn/status: connection reset',
  ],
  [{ type: 'invalid_answer', seconds: null }, '/v1/vpn/status: invalid answer'],
  [{ type: 'tunnel_status', status: 'stopped' }, 'tunnel status stopped'],
  [{ type: 'no_api_key', file: 'vpn.env' }, 'no API key in vpn.env'],
])('%j', (cause, text) => {
  const status = failedStatus(
    'start_gluetun',
    'start_unit',
    'no_connection',
    cause,
  );

  expect(failureText(status)).toBe(`Gluetun: ${text}`);
});

test('wrong answer of /whoami', () => {
  const status = failedStatus(
    'check_address',
    'request_through_vpn',
    'no_connection',
    { type: 'invalid_answer', seconds: null },
  );

  expect(failureText(status)).toBe(
    'Address: /whoami: answer isn’t an IPv4 address',
  );
});

test.each([
  [1, 'Next try in 1 s'],
  [28, 'Next try in 28 s'],
  [59, 'Next try in 59 s'],
  [60, 'Next try in 1 min'],
  [119, 'Next try in 1 min'],
  [120, 'Next try in 2 min'],
  [299, 'Next try in 4 min'],
  [300, 'Next try in 5 min'],
])('%i seconds left: %s', (seconds, text) => {
  expect(nextTryText(seconds)).toBe(text);
});
