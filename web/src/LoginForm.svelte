<script lang="ts">
  import Form from './Form.svelte';
  import {
    logIn,
    type AccountField,
    type FormError,
    type RequestFailure,
  } from './account';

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
      ...(!name.trim() && { name: 'Name is missing' }),
      ...(!password && { password: 'Password is missing' }),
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
      formError = { text: 'Wrong name or password', focus: 'password' };
    }
  }
</script>

<Form
  title="Log in"
  button="Log in"
  passwordAutocomplete="current-password"
  {errors}
  {formError}
  onsubmit={submit}
/>
