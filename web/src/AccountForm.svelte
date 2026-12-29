<script lang="ts">
  import Form from './Form.svelte';
  import {
    createAccount,
    type AccountField,
    type CreateResult,
  } from './account';
  import type { RequestFailure } from './request';

  interface Props {
    code: string;
    oncreated: () => Promise<void>;
    oninvalid: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { code, oncreated, oninvalid, onfailed }: Props = $props();

  const wrongTexts: Record<AccountField, string> = {
    name: 'Enter a name',
    password: 'Enter at least 12 characters',
  };

  let errors = $state<Partial<Record<AccountField, string>>>({});

  async function submit(name: string, password: string) {
    let result: CreateResult;
    try {
      result = await createAccount(code, name, password);
    } catch (failure) {
      onfailed(failure as RequestFailure);
      return;
    }

    if (result === 'created') {
      await oncreated();
    } else if (result === 'invalid_link') {
      oninvalid();
    } else {
      errors =
        result === 'name_taken'
          ? { name: 'Already taken' }
          : Object.fromEntries(
              result.wrong.map((field) => [field, wrongTexts[field]]),
            );
    }
  }
</script>

<Form
  title="Create your account"
  button="Create account"
  passwordAutocomplete="new-password"
  bind:errors
  onsubmit={submit}
/>
