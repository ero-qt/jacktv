<script lang="ts">
  import { tick } from 'svelte';

  import {
    createAccount,
    type AccountField,
    type CreateResult,
    type RequestFailure,
  } from './account';

  interface Props {
    code: string;
    oncreated: () => void;
    oninvalid: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { code, oncreated, oninvalid, onfailed }: Props = $props();

  const fields = [
    { id: 'name', label: 'Name', type: 'text', autocomplete: 'username' },
    {
      id: 'password',
      label: 'Password',
      type: 'password',
      autocomplete: 'new-password',
    },
  ] as const;

  const wrongTexts: Record<AccountField, string> = {
    name: 'Name is missing',
    password: 'Password needs at least 12 characters',
  };

  let running = $state(false);
  let errors = $state<Partial<Record<AccountField, string>>>({});

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = event.target as HTMLFormElement;
    const input = new FormData(form);

    let result: CreateResult;
    running = true;
    try {
      result = await createAccount(
        code,
        input.get('name') as string,
        input.get('password') as string,
      );
    } catch (failure) {
      onfailed(failure as RequestFailure);
      return;
    } finally {
      running = false;
    }

    await show(result, form);
  }

  async function show(result: CreateResult, form: HTMLFormElement) {
    if (result === 'created') {
      oncreated();
    } else if (result === 'invalid_link') {
      oninvalid();
    } else {
      errors =
        result === 'name_taken'
          ? { name: 'Name is already taken' }
          : Object.fromEntries(
              result.wrong.map((field) => [field, wrongTexts[field]]),
            );

      await tick();
      form.querySelector<HTMLInputElement>('[aria-invalid]')?.focus();
    }
  }
</script>

<h1 class="font-title text-title text-balance">Create your account</h1>
<form class="mt-7 grid gap-5" novalidate onsubmit={submit}>
  {#each fields as { id, label, type, autocomplete }}
    <div class="grid gap-1.75">
      <label class="text-label font-semibold" for={id}>{label}</label>
      <input
        {id}
        name={id}
        {type}
        {autocomplete}
        aria-invalid={errors[id] ? 'true' : undefined}
        aria-describedby={errors[id] ? `${id}-error` : undefined}
        class="w-full rounded-field border border-line bg-field px-4 py-3 aria-[invalid=true]:border-bad aria-[invalid=true]:inset-ring aria-[invalid=true]:inset-ring-bad"
      />
      {#if errors[id]}
        <p id="{id}-error" class="text-note text-bad">{errors[id]}</p>
      {/if}
    </div>
  {/each}
  <button
    class="w-full cursor-pointer rounded-field bg-main px-5 py-3.25 font-semibold text-on-main disabled:cursor-default disabled:opacity-35"
    disabled={running}
  >
    Create account
  </button>
</form>
