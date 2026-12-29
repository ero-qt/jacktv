<script lang="ts">
  import AccountForm from './AccountForm.svelte';
  import LoggedIn from './LoggedIn.svelte';
  import LoginForm from './LoginForm.svelte';
  import Strip from './Strip.svelte';
  import {
    checkLink,
    readAccount,
    type Account,
    type RequestFailure,
  } from './account';

  interface Message {
    title: string;
    detail?: string;
  }

  type Screen =
    'account-form' | 'login-form' | { account: Account } | { message: Message };

  const invalidLink: Screen = {
    message: {
      title: 'Invalid link',
      detail: 'This link was already used or is incomplete.',
    },
  };
  const cookieNotSaved: Screen = {
    message: {
      title: 'Login failed',
      detail: "The browser didn't save the session cookie.",
    },
  };

  // removes the code from the address bar so that it doesn't stay in the browser's history
  const code = location.hash.slice(1);
  history.replaceState(null, '', location.pathname + location.search);

  let screen = $state<Screen>();
  const finished = $derived(
    typeof screen === 'object' && 'account' in screen ? 1 : 0,
  );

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
      screen = account ? { account } : withoutSession;
    } catch (failure) {
      showFailure(failure as RequestFailure);
    }
  }

  function showFailure(failure: RequestFailure) {
    screen = { message: failure };
  }
</script>

<!-- reloads the page because the browser doesn't do it when only the part after # changes -->
<svelte:window onhashchange={() => location.reload()} />

<Strip {finished} />
<main
  class="grid grow content-center justify-items-center px-5 pt-8 pb-12 text-body"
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
    {:else if screen && 'account' in screen}
      <LoggedIn
        name={screen.account.name}
        onloggedout={() => (screen = 'login-form')}
        onfailed={showFailure}
      />
    {:else if screen}
      <h1 class="font-title text-title text-balance">{screen.message.title}</h1>
      {#if screen.message.detail}
        <p class="mt-3 text-note text-soft">{screen.message.detail}</p>
      {/if}
    {/if}
  </div>
</main>
