<script lang="ts">
  import Form, { type FormError } from './Form.svelte';
  import { logIn, type AccountField, type LoginResult } from './account';
  import type { RequestFailure } from './request';

  interface Props {
    onloggedin: () => Promise<void>;
    onfailed: (failure: RequestFailure) => void;
  }

  let { onloggedin, onfailed }: Props = $props();

  let errors = $state<Partial<Record<AccountField, string>>>({});
  let formError = $state<FormError>();

  async function submit(name: string, password: string) {
    formError = undefined;
    errors = {
      ...(!name.trim() && { name: 'Enter a name' }),
      ...(!password && { password: 'Enter a password' }),
    };
    if (errors.name || errors.password) {
      return;
    }

    let result: LoginResult;
    try {
      result = await logIn(name, password);
    } catch (failure) {
      onfailed(failure as RequestFailure);
      return;
    }

    if (result === 'logged_in') {
      await onloggedin();
    } else if (result === 'wrong') {
      formError = { text: 'Wrong name or password', wrongInput: true };
    } else {
      formError = { text: retryText(result.retrySeconds), wrongInput: false };
    }
  }

  function retryText(seconds: number | null) {
    return seconds === null
      ? 'Try again later'
      : `Try again in ${Math.ceil(seconds / 60)} min`;
  }
</script>

<Form
  title="Log in"
  button="Log in"
  passwordAutocomplete="current-password"
  bind:errors
  bind:formError
  onsubmit={submit}
/>
