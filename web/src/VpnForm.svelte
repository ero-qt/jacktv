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
    nextTryText,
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

  const pollMilliseconds = {
    // often enough to show most actions of a run
    running: 250,
    finished: 5000,
    // counts down the seconds until the next run
    failed: 1000,
  };
  // name of the file on the server, for a file without a known name
  const savedName = 'wg0.conf';

  let input = $state<HTMLInputElement>();
  let tryAgainButton = $state<HTMLButtonElement>();
  let report = $state<Report>();
  let readingReport = $state(false);
  let file = $state<File>();
  let fileError = $state<string>();
  let missing = $state<VpnKey[]>([]);
  let dragging = $state(false);
  let starting = $state(false);
  // keeps the input of `New file` while its file dialog is open because the next run would otherwise
  // remove the input and lose the chosen file
  let choosing = $state(false);

  const saving = $derived(file !== undefined && !status);
  const canTryAgain = $derived(status?.status === 'failed');
  const offersNewFile = $derived(
    status?.status === 'failed' && !appFailed(status),
  );
  const title = $derived.by(() => {
    if (status?.status === 'finished') {
      return 'Setup finished';
    }
    return status?.finished_before ? 'Apps stopped' : 'Add your VPN';
  });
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
  let latestPoll = 0;
  onMount(() => pollLater(performance.now()));
  onDestroy(() => {
    destroyed = true;
    clearTimeout(pollTimer);
  });

  function choose() {
    choosing = false;
    const files = Array.from(input!.files ?? []);
    // lets people choose the same file again because browsers only report a changed value
    input!.value = '';
    save(files);
  }

  function drop(event: DragEvent) {
    dragging = false;
    if (starting) {
      return;
    }
    save(Array.from(event.dataTransfer?.files ?? []));
  }

  async function save(files: File[]) {
    if (saving || files.length === 0) {
      return;
    }
    stopPolling();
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
      result = await saveVpnFile(files[0].name, content);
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
    stopPolling();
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
      // focuses again because `poll` can't focus the button while it's disabled
      await focusTryAgain();
    }
  }

  /** Returns whether a failed run repeats by itself. */
  function repeatsByItself(
    status: VpnStatus,
  ): status is VpnStatus & { next_try_seconds: number } {
    return typeof status.next_try_seconds === 'number';
  }

  /** Polls again unless the status can't change by itself. */
  function pollLater(lastStart: number) {
    if (!status || (status.status === 'failed' && !repeatsByItself(status))) {
      return;
    }

    // counts from the start of the last poll because the countdown would otherwise skip seconds
    const nextStart = lastStart + pollMilliseconds[status.status];
    pollTimer = window.setTimeout(poll, nextStart - performance.now());
  }

  /**
   * Stops the timer of the next poll and drops the answer of a running poll because it's older than
   * the next change.
   */
  function stopPolling() {
    clearTimeout(pollTimer);
    latestPoll++;
  }

  async function poll() {
    stopPolling();
    const number = latestPoll;
    const start = performance.now();

    let result: StatusResult;
    try {
      result = await readVpnStatus();
    } catch (failure) {
      if (destroyed || number !== latestPoll) {
        return;
      }
      // keeps an open page through a restart of the server or a short network failure
      if (status?.status === 'finished' || status?.finished_before) {
        pollLater(start);
      } else {
        onfailed(failure as RequestFailure);
      }
      return;
    }

    if (destroyed || number !== latestPoll) {
      return;
    }
    if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'not_saved') {
      status = undefined;
      await enableInput();
    } else {
      status = result;
      pollLater(start);
      await focusTryAgain();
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
    await tick();
    input?.focus();
  }

  /** Focuses `Try again` after a failed VPN step if the focused element was removed. */
  async function focusTryAgain() {
    await tick();
    if (
      status &&
      offersNewFile &&
      !repeatsByItself(status) &&
      document.activeElement === document.body
    ) {
      tryAgainButton?.focus();
    }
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
    <p class="min-w-0 flex-1 truncate tabular-nums">
      {repeatsByItself(status)
        ? nextTryText(status.next_try_seconds)
        : (status.file_name ?? savedName)}
    </p>
    {#if offersNewFile || choosing}
      <!-- has padding because the text alone is too small to touch -->
      <label
        hidden={!offersNewFile}
        class="-my-3 py-3 font-semibold whitespace-nowrap text-ink underline underline-offset-4 not-has-disabled:cursor-pointer"
        ondrop={drop}
      >
        New file
        <input
          bind:this={input}
          type="file"
          class="sr-only"
          disabled={starting}
          onclick={() => (choosing = true)}
          oncancel={() => (choosing = false)}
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
    bind:this={tryAgainButton}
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
