<script lang="ts">
  import { onDestroy, onMount, tick } from 'svelte';

  import Noise from './Noise.svelte';
  import Report from './Report.svelte';
  import ReportIcon from './ReportIcon.svelte';
  import TryAgainIcon from './TryAgainIcon.svelte';
  import VpnSteps from './VpnSteps.svelte';
  import type { RequestFailure } from './request';
  import {
    appFailed,
    failureText,
    readVpnStatus,
    saveVpnFile,
    type SaveResult,
    startApps,
    type StartResult,
    stepTitle,
    type StatusResult,
    type VpnKey,
    type VpnStatus,
  } from './vpn';

  interface Props {
    /** Status of the latest run, `undefined` before a file is saved. */
    status?: VpnStatus;
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { status = $bindable(), onloggedout, onfailed }: Props = $props();

  // often enough to show most actions of a run
  const pollMilliseconds = 250;
  // name of the saved file on the server
  const savedName = 'wg0.conf';

  let input = $state<HTMLInputElement>();
  let report = $state<Report>();
  let readingReport = $state(false);
  let file = $state<File>();
  let fileError = $state<string>();
  let missing = $state<VpnKey[]>([]);
  let dragging = $state(false);
  let starting = $state(false);

  const saving = $derived(file !== undefined && !status);
  const canTryAgain = $derived(status !== undefined && appFailed(status));
  const needsNewFile = $derived(status?.status === 'failed' && !canTryAgain);
  const title = $derived(
    status?.status === 'finished' ? 'Setup finished' : 'Add your VPN',
  );
  const announcement = $derived.by(() => {
    if (status?.status === 'finished') {
      return title;
    }
    if (status?.status === 'failed') {
      return failureText(status);
    }
    const step = status?.steps.find(({ state }) => state === 'running');
    return step && stepTitle(step);
  });

  // ignores answers after a logout because they would replace the login form
  let destroyed = false;
  let pollTimer: number | undefined;
  onMount(() => {
    if (status?.status === 'running') {
      pollLater();
    }
  });
  onDestroy(() => {
    destroyed = true;
    clearTimeout(pollTimer);
  });

  function choose() {
    const files = Array.from(input!.files ?? []);
    // lets people choose the same file again because browsers only report a changed value
    input!.value = '';
    save(files);
  }

  function drop(event: DragEvent) {
    dragging = false;
    save(Array.from(event.dataTransfer?.files ?? []));
  }

  async function save(files: File[]) {
    if (saving || files.length === 0) {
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
      await poll();
    } else if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'too_large') {
      await showError('The file is too large');
    } else {
      await showError('Missing in the file:', result.missing);
    }
  }

  async function tryAgain() {
    starting = true;
    let result: StartResult;
    try {
      result = await startApps();
    } catch (failure) {
      if (!destroyed) {
        onfailed(failure as RequestFailure);
      }
      return;
    }

    if (destroyed) {
      return;
    }
    if (result === 'logged_out') {
      onloggedout();
    } else {
      await poll();
      starting = false;
    }
  }

  function pollLater() {
    // clears the timer because 2 polls can run at once if `Show report` and `Try again` are
    // pressed together
    clearTimeout(pollTimer);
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
    if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'not_saved') {
      status = undefined;
      await enableInput();
    } else {
      status = result;
      if (result.status === 'running') {
        pollLater();
      } else if (result.status === 'failed' && !appFailed(result)) {
        await focusInput();
      }
    }
  }

  async function showError(text: string, keys: VpnKey[] = []) {
    fileError = text;
    missing = keys;
    status = undefined;
    await enableInput();
  }

  async function enableInput() {
    file = undefined;
    await focusInput();
  }

  async function focusInput() {
    await tick();
    input?.focus();
  }
</script>

<!-- cancels both events because browsers open a file that is dropped beside the box -->
<svelte:window
  ondragover={(event) => event.preventDefault()}
  ondrop={(event) => event.preventDefault()}
/>

<h1 class="font-title text-title text-balance">{title}</h1>
<p role="status" class="sr-only">{announcement}</p>
{#if status}
  <div class="mt-3 flex gap-3 text-note text-soft">
    <p class="min-w-0 flex-1 truncate">
      {file?.name ?? savedName}
    </p>
    {#if needsNewFile}
      <!-- has padding because the text alone is too small to touch -->
      <label
        class="-my-3 cursor-pointer py-3 font-semibold whitespace-nowrap text-ink underline underline-offset-4"
        ondrop={drop}
      >
        New file
        <input
          bind:this={input}
          type="file"
          class="sr-only"
          onchange={choose}
        />
      </label>
    {/if}
  </div>
  <VpnSteps {status}>
    {#snippet failedAction()}
      <button
        class="-my-1 shrink-0 cursor-pointer rounded-field border border-line bg-page p-2.5 text-ink disabled:cursor-default"
        aria-label="Show report"
        title="Show report"
        disabled={readingReport}
        aria-busy={readingReport}
        onclick={() => report?.show()}
      >
        <ReportIcon />
      </button>
    {/snippet}
  </VpnSteps>
{:else}
  <p id="file-hint" class="mt-3 text-note text-soft">
    Create a separate file for this server at your VPN provider.
  </p>
  <label
    data-dragging={(dragging && !saving) || undefined}
    class={[
      'relative isolate mt-3 block overflow-clip rounded-field border-2 border-dashed border-line bg-field px-1 py-24 text-center text-label font-semibold',
      'has-disabled:border-solid not-has-disabled:cursor-pointer',
      'has-aria-invalid:border-bad data-dragging:border-solid data-dragging:border-ink',
    ]}
    ondragover={() => (dragging = !saving)}
    ondragleave={() => (dragging = false)}
    ondrop={drop}
  >
    {#if saving}
      <span class="flex justify-center gap-2">
        <span class="truncate">{file?.name}</span>
        <span class="font-normal text-soft">Saving</span>
      </span>
      <Noise class="mask-(image:--mask-noise) opacity-noise-box" />
    {:else}
      Drop or choose a WireGuard file
    {/if}
    <input
      bind:this={input}
      type="file"
      class="sr-only"
      disabled={saving}
      aria-invalid={fileError ? 'true' : undefined}
      aria-describedby={fileError ? 'file-hint file-error' : 'file-hint'}
      onchange={choose}
    />
  </label>
{/if}
{#if fileError}
  <div id="file-error" class="mt-3 text-note text-bad">
    <p class="wrap-anywhere">{fileError}</p>
    {#if missing.length > 0}
      <ul class="list-disc pl-5">
        {#each missing as key}
          <li>{key}</li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}
{#if canTryAgain}
  <button
    class="relative isolate mt-3 ml-auto block cursor-pointer overflow-clip rounded-field bg-main p-3.75 text-on-main disabled:cursor-default"
    aria-label="Try again"
    title="Try again"
    disabled={starting}
    aria-busy={starting}
    onclick={tryAgain}
  >
    <TryAgainIcon />
    {#if starting}
      <Noise class="mask-(image:--mask-noise) opacity-noise-button" />
    {/if}
  </button>
{/if}
{#if status}
  <!-- stays during the next run because the report can still be open -->
  <Report
    bind:this={report}
    bind:loading={readingReport}
    {onloggedout}
    {onfailed}
    onoutdated={poll}
  />
{/if}
