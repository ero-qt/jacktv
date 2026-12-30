<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';

  import Noise from './Noise.svelte';
  import type { RequestFailure } from './request';
  import {
    failureText,
    readVpnStatus,
    saveVpnFile,
    type SaveResult,
    type StatusResult,
    type VpnFailure,
    type VpnKey,
    type VpnStep,
  } from './vpn';

  interface Props {
    /** Step or failure of the VPN test, `undefined` before a file is saved. */
    status?: VpnStep | VpnFailure;
    onconnected: () => void;
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let {
    status = $bindable(),
    onconnected,
    onloggedout,
    onfailed,
  }: Props = $props();

  const pollMilliseconds = 1000;
  const stepTexts = { connecting: 'Connecting', testing: 'Testing' };

  let input: HTMLInputElement;
  let file = $state<File>();
  let fileError = $state<string>();
  let missing = $state<VpnKey[]>([]);
  let dragging = $state(false);

  const step = $derived(
    typeof status === 'string' ? stepTexts[status] : file && 'Saving',
  );
  const error = $derived(
    fileError ?? (typeof status === 'object' ? failureText(status) : undefined),
  );

  // ignores answers after a logout because they would replace the login form
  let destroyed = false;
  let pollTimer: number | undefined;
  onMount(() => {
    if (step) {
      pollLater();
    }
  });
  onDestroy(() => {
    destroyed = true;
    clearTimeout(pollTimer);
  });

  function choose() {
    const files = Array.from(input.files ?? []);
    // lets people choose the same file again because browsers only report a changed value
    input.value = '';
    save(files);
  }

  function drop(event: DragEvent) {
    dragging = false;
    save(Array.from(event.dataTransfer?.files ?? []));
  }

  async function save(files: File[]) {
    if (step || files.length === 0) {
      return;
    }
    if (files.length > 1) {
      await showError('Drop 1 file');
      return;
    }

    [file] = files;
    fileError = undefined;
    missing = [];
    status = undefined;

    let content: ArrayBuffer;
    try {
      content = await files[0].arrayBuffer();
    } catch {
      await showError('Can’t read the file');
      return;
    }
    if (destroyed) {
      return;
    }

    let result: SaveResult;
    try {
      result = await saveVpnFile(content);
    } catch (failure) {
      if (!destroyed) {
        onfailed(failure as RequestFailure);
      }
      return;
    }

    if (destroyed) {
      return;
    }
    if (result === 'saved') {
      status = 'connecting';
      pollLater();
    } else if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'too_large') {
      await showError('The file is too large');
    } else {
      await showError('Missing in the file:', result.missing);
    }
  }

  function pollLater() {
    pollTimer = window.setTimeout(poll, pollMilliseconds);
  }

  async function poll() {
    let result: StatusResult;
    try {
      result = await readVpnStatus();
    } catch (failure) {
      if (!destroyed) {
        onfailed(failure as RequestFailure);
      }
      return;
    }

    if (destroyed) {
      return;
    }
    if (result === 'connected') {
      onconnected();
    } else if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'not_saved') {
      status = undefined;
      await enableInput();
    } else if (typeof result === 'object') {
      status = result;
      await enableInput();
    } else {
      status = result;
      pollLater();
    }
  }

  async function showError(text: string, keys: VpnKey[] = []) {
    fileError = text;
    missing = keys;
    await enableInput();
  }

  async function enableInput() {
    file = undefined;

    await tick();
    input?.focus();
  }
</script>

<!-- cancels both events because browsers open a file that is dropped beside the box -->
<svelte:window
  ondragover={(event) => event.preventDefault()}
  ondrop={(event) => event.preventDefault()}
/>

<h1 class="font-title text-title text-balance">Add your VPN</h1>
<p id="file-hint" class="mt-3 text-note text-soft">
  Create a separate file for this server at your VPN provider.
</p>
<label
  data-dragging={(dragging && !step) || undefined}
  class={[
    'relative isolate mt-7 block overflow-clip rounded-field border-2 border-dashed border-line bg-field px-4 py-24 text-center font-semibold',
    'has-disabled:border-solid not-has-disabled:cursor-pointer',
    'has-aria-invalid:border-bad data-dragging:border-solid data-dragging:border-ink',
  ]}
  ondragover={() => (dragging = true)}
  ondragleave={() => (dragging = false)}
  ondrop={drop}
>
  {#if step}
    {#if file}
      <span class="truncate">{file.name}</span>
    {/if}
    <span class="font-normal text-soft">{step}</span>
    <Noise class="opacity-noise-box" />
  {:else}
    Drop or choose a WireGuard file
  {/if}
  <input
    bind:this={input}
    type="file"
    class="sr-only"
    disabled={step !== undefined}
    aria-invalid={error ? 'true' : undefined}
    aria-describedby={error ? 'file-hint file-error' : 'file-hint'}
    onchange={choose}
  />
</label>
{#if error}
  <div id="file-error" class="mt-3 text-note text-bad">
    <p class="wrap-anywhere">{error}</p>
    {#if missing.length > 0}
      <ul class="list-disc pl-5">
        {#each missing as key}
          <li>{key}</li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}
