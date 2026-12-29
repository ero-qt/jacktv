<script lang="ts">
  import Form from './Form.svelte';
  import { logIn, type AccountField } from './account';
  import type { RequestFailure } from './request';

  interface Props {
    onloggedin: () => Promise<void>;
    onfailed: (failure: RequestFailure) => void;
  }

  let { onloggedin, onfailed }: Props = $props();

  let errors = $state<Partial<Record<AccountField, string>>>({});
  let formError = $state<string>();

  async function submit(name: string, password: string) {
    formError = undefined;
    errors = {
      ...(!name.trim() && { name: 'Enter a name' }),
      ...(!password && { password: 'Enter a password' }),
    };
    if (errors.name || errors.password) {
      return;
    }

    let right: boolean;
    try {
      right = await logIn(name, password);
    } catch (failure) {
      onfailed(failure as RequestFailure);
      return;
    }

    if (right) {
      await onloggedin();
    } else {
      formError = 'Wrong name or password';
    }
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
