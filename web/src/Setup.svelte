<script lang="ts">
  import AccountForm from './AccountForm.svelte';
  import LogOut from './LogOut.svelte';
  import LoginForm from './LoginForm.svelte';
  import Strip from './Strip.svelte';
  import VpnForm from './VpnForm.svelte';
  import { checkLink, readAccount } from './account';
  import type { RequestFailure } from './request';
  import { readVpnStatus, type VpnFailure, type VpnStep } from './vpn';

  interface Message {
    title: string;
    detail?: string;
  }

  type Screen =
    | 'account-form'
    | 'login-form'
    | 'vpn-form'
    | 'vpn-connected'
    | { friendName: string }
    | { message: Message };

  const invalidLink: Screen = {
    message: {
      title: 'Invalid link',
      detail: 'This link was already used or is incomplete.',
    },
  };
  const cookieNotSaved: Screen = {
    message: {
      title: 'Login failed',
      detail: 'The browser didn’t save the session cookie.',
    },
  };

  // removes the code from the address bar so that it doesn't stay in the browser's history
  const code = location.hash.slice(1);
  history.replaceState(null, '', location.pathname + location.search);

  let screen = $state<Screen>();
  const loggedIn = $derived(
    screen === 'vpn-form' ||
      screen === 'vpn-connected' ||
      (typeof screen === 'object' && 'friendName' in screen),
  );
  let vpnStatus = $state<VpnStep | VpnFailure>();
  // counts the account, the saved file, the connection and the test
  const finished = $derived.by(() => {
    if (screen === 'vpn-connected') {
      return 4;
    }
    if (screen === 'vpn-form' && typeof vpnStatus === 'string') {
      return vpnStatus === 'testing' ? 3 : 2;
    }
    return loggedIn ? 1 : 0;
  });

  if (code) {
    checkLink(code).then(
      (valid) => (screen = valid ? 'account-form' : invalidLink),
      showFailure,
    );
  } else {
    showAccount('login-form');
  }

  async function showAccount(withoutSession: Screen) {
    try {
      const account = await readAccount();
      if (!account) {
        screen = withoutSession;
      } else if (account.admin) {
        await showVpn();
      } else {
        screen = { friendName: account.name };
      }
    } catch (failure) {
      showFailure(failure as RequestFailure);
    }
  }

  async function showVpn() {
    const result = await readVpnStatus();

    if (result === 'logged_out') {
      screen = 'login-form';
    } else if (result === 'connected') {
      screen = 'vpn-connected';
    } else {
      vpnStatus = result === 'not_saved' ? undefined : result;
      screen = 'vpn-form';
    }
  }

  function showFailure(failure: RequestFailure) {
    screen = { message: failure };
  }
</script>

<!-- reloads the page because the browser doesn't do it when only the part after # changes -->
<svelte:window onhashchange={() => location.reload()} />

<Strip {finished} />
{#if loggedIn}
  <header class="absolute top-strip right-0 px-5 pt-3">
    <LogOut
      onloggedout={() => (screen = 'login-form')}
      onfailed={showFailure}
    />
  </header>
{/if}
<main
  class="mt-page-top grid grow content-start justify-items-center px-5 pb-12 text-body"
>
  <div class="w-full max-w-view">
    {#if screen === 'account-form'}
      <AccountForm
        {code}
        oncreated={() => showAccount(cookieNotSaved)}
        oninvalid={() => (screen = invalidLink)}
        onfailed={showFailure}
      />
    {:else if screen === 'login-form'}
      <LoginForm
        onloggedin={() => showAccount(cookieNotSaved)}
        onfailed={showFailure}
      />
    {:else if screen === 'vpn-form'}
      <VpnForm
        bind:status={vpnStatus}
        onconnected={() => (screen = 'vpn-connected')}
        onloggedout={() => (screen = 'login-form')}
        onfailed={showFailure}
      />
    {:else if screen === 'vpn-connected'}
      <h1 class="font-title text-title text-balance">VPN connected</h1>
    {:else if screen && 'friendName' in screen}
      <h1 class="font-title text-title text-balance wrap-anywhere">
        Logged in as {screen.friendName}
      </h1>
    {:else if screen}
      <h1 class="font-title text-title text-balance">{screen.message.title}</h1>
      {#if screen.message.detail}
        <p class="mt-3 text-note text-soft">{screen.message.detail}</p>
      {/if}
    {/if}
  </div>
</main>
