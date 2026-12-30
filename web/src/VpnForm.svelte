<script lang="ts">
  import { onDestroy, tick } from 'svelte';

  import Noise from './Noise.svelte';
  import type { RequestFailure } from './request';
  import { saveVpnFile, type SaveResult, type VpnKey } from './vpn';

  interface Props {
    onsaved: () => void;
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { onsaved, onloggedout, onfailed }: Props = $props();

  let input: HTMLInputElement;
  let savingFile = $state<File>();
  let error = $state<string>();
  let missing = $state<VpnKey[]>([]);
  let dragging = $state(false);

  // stops the save after a logout because its answer would replace the login form
  let destroyed = false;
  onDestroy(() => (destroyed = true));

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
    if (savingFile || files.length === 0) {
      return;
    }
    if (files.length > 1) {
      await showError('Drop 1 file');
      return;
    }

    [savingFile] = files;
    error = undefined;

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
      onsaved();
    } else if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'too_large') {
      await showError('The file is too large');
    } else {
      await showError('Missing in the file:', result.missing);
    }
  }

  async function showError(text: string, keys: VpnKey[] = []) {
    savingFile = undefined;
    error = text;
    missing = keys;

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
  data-dragging={(dragging && !savingFile) || undefined}
  class={[
    'relative isolate mt-7 block overflow-clip rounded-field border-2 border-dashed border-line bg-field px-4 py-24 text-center font-semibold',
    'has-disabled:border-solid not-has-disabled:cursor-pointer',
    'has-aria-invalid:border-bad data-dragging:border-solid data-dragging:border-ink',
  ]}
  ondragover={() => (dragging = true)}
  ondragleave={() => (dragging = false)}
  ondrop={drop}
>
  {#if savingFile}
    <span class="truncate">{savingFile.name}</span>
    <span class="font-normal text-soft">Saving</span>
    <Noise class="opacity-noise-box" />
  {:else}
    Drop or choose a WireGuard file
  {/if}
  <input
    bind:this={input}
    type="file"
    class="sr-only"
    disabled={savingFile !== undefined}
    aria-invalid={error ? 'true' : undefined}
    aria-describedby={error ? 'file-hint file-error' : 'file-hint'}
    onchange={choose}
  />
</label>
{#if error}
  <div id="file-error" class="mt-3 text-note text-bad">
    <p>{error}</p>
    {#if missing.length > 0}
      <ul class="list-disc pl-5">
        {#each missing as key}
          <li>{key}</li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}
