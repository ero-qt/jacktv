<script module lang="ts">
  export interface FormError {
    text: string;
    /** Whether the boxes turn red and the password is removed. */
    wrongInput: boolean;
  }
</script>

<script lang="ts">
  import { tick } from 'svelte';

  import Noise from './Noise.svelte';
  import type { AccountField } from './account';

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
    errors = $bindable(),
    formError = $bindable(),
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
    return formError && 'password-error';
  }

  function errorText(field: AccountField) {
    return (
      errors[field] ?? (field === 'password' ? formError?.text : undefined)
    );
  }

  function removeError(field: AccountField) {
    errors = { ...errors, [field]: undefined };
    formError = undefined;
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
    if (formError) {
      const password = form.querySelector<HTMLInputElement>('#password')!;
      if (formError.wrongInput) {
        password.value = '';
      }
      password.focus();
    } else {
      form.querySelector<HTMLInputElement>('[aria-invalid]')?.focus();
    }
  }
</script>

<h1 class="font-title text-title text-balance">{title}</h1>
<form class="mt-7 grid gap-5" novalidate onsubmit={submit}>
  {#each fields as { id, label, type, autocomplete }}
    <div class="grid gap-1.75">
      <div class="flex items-baseline justify-between gap-3 text-label">
        <label class="font-semibold" for={id}>{label}</label>
        {#if errorText(id)}
          <p id="{id}-error" class="text-note leading-tight text-bad">
            {errorText(id)}
          </p>
        {/if}
      </div>
      <!-- keeps names as typed because `Ada` and `ada` are different names -->
      <input
        {id}
        name={id}
        {type}
        {autocomplete}
        autocapitalize="none"
        spellcheck="false"
        aria-invalid={errors[id] || formError?.wrongInput ? 'true' : undefined}
        aria-describedby={errorId(id)}
        class="w-full rounded-field border border-line bg-field px-4 py-3 aria-[invalid=true]:border-bad aria-[invalid=true]:inset-ring aria-[invalid=true]:inset-ring-bad"
        oninput={() => removeError(id)}
      />
    </div>
  {/each}
  <button
    class="relative isolate w-full cursor-pointer overflow-clip rounded-field bg-main px-5 py-3.25 font-semibold text-on-main disabled:cursor-default"
    disabled={running}
    aria-busy={running}
  >
    {button}
    {#if running}
      <Noise class="mask-(image:--mask-noise) opacity-noise-button" />
    {/if}
  </button>
</form>
