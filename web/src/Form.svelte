<script lang="ts">
  import { tick } from 'svelte';

  import type { AccountField, FormError } from './account';

  interface Props {
    title: string;
    button: string;
    passwordAutocomplete: 'current-password' | 'new-password';
    errors: Partial<Record<AccountField, string>>;
    formError?: FormError;
    onsubmit: (name: string, password: string) => Promise<void>;
  }

  let {
    title,
    button,
    passwordAutocomplete,
    errors,
    formError,
    onsubmit,
  }: Props = $props();

  const fields = $derived([
    { id: 'name', label: 'Name', type: 'text', autocomplete: 'username' },
    {
      id: 'password',
      label: 'Password',
      type: 'password',
      autocomplete: passwordAutocomplete,
    },
  ] as const);

  let running = $state(false);

  function errorId(field: AccountField) {
    if (errors[field]) {
      return `${field}-error`;
    }
    return formError && 'form-error';
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    const form = event.target as HTMLFormElement;
    const input = new FormData(form);

    running = true;
    try {
      await onsubmit(
        input.get('name') as string,
        input.get('password') as string,
      );
    } finally {
      running = false;
    }

    await tick();
    form
      .querySelector<HTMLInputElement>(
        formError ? `#${formError.focus}` : '[aria-invalid]',
      )
      ?.focus();
  }
</script>

<h1 class="font-title text-title text-balance">{title}</h1>
<form class="mt-7 grid gap-5" novalidate onsubmit={submit}>
  {#each fields as { id, label, type, autocomplete }}
    <div class="grid gap-1.75">
      <label class="text-label font-semibold" for={id}>{label}</label>
      <!-- keeps names as typed because `Ada` and `ada` are different names -->
      <input
        {id}
        name={id}
        {type}
        {autocomplete}
        autocapitalize="none"
        spellcheck="false"
        aria-invalid={errorId(id) ? 'true' : undefined}
        aria-describedby={errorId(id)}
        class="w-full rounded-field border border-line bg-field px-4 py-3 aria-[invalid=true]:border-bad aria-[invalid=true]:inset-ring aria-[invalid=true]:inset-ring-bad"
      />
      {#if errors[id]}
        <p id="{id}-error" class="text-note text-bad">{errors[id]}</p>
      {/if}
    </div>
  {/each}
  {#if formError}
    <p id="form-error" class="text-note text-bad">{formError.text}</p>
  {/if}
  <button
    class="w-full cursor-pointer rounded-field bg-main px-5 py-3.25 font-semibold text-on-main disabled:cursor-default disabled:opacity-35"
    disabled={running}
  >
    {button}
  </button>
</form>
