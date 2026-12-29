<script lang="ts">
  import AccountForm from './AccountForm.svelte';
  import Strip from './Strip.svelte';
  import { checkLink, type RequestFailure } from './account';

  interface Message {
    title: string;
    detail?: string;
  }

  const invalidLink: Message = {
    title: 'Invalid link',
    detail: 'This link was already used or is incomplete.',
  };

  // removes the code from the address bar so that it doesn't stay in the browser's history
  const code = location.hash.slice(1);
  history.replaceState(null, '', location.pathname + location.search);

  let screen = $state<'form' | Message>();
  let finished = $state(0);

  checkLink(code).then(
    (valid) => (screen = valid ? 'form' : invalidLink),
    (failure: RequestFailure) => (screen = failure),
  );
</script>

<!-- reloads the page because the browser doesn't do it when only the part after # changes -->
<svelte:window onhashchange={() => location.reload()} />

<Strip {finished} />
<main
  class="grid grow content-center justify-items-center px-5 pt-8 pb-12 text-body"
>
  <div class="w-full max-w-view">
    {#if screen === 'form'}
      <AccountForm
        {code}
        oncreated={() => {
          finished = 1;
          screen = { title: 'Account created' };
        }}
        oninvalid={() => (screen = invalidLink)}
        onfailed={(failure) => (screen = failure)}
      />
    {:else if screen}
      <h1 class="font-title text-title text-balance">{screen.title}</h1>
      {#if screen.detail}
        <p class="mt-3 text-note text-soft">{screen.detail}</p>
      {/if}
    {/if}
  </div>
</main>
