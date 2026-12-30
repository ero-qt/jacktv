<script lang="ts">
  import { onDestroy, tick } from 'svelte';

  import CloseIcon from './CloseIcon.svelte';
  import CopyIcon from './CopyIcon.svelte';
  import type { RequestFailure } from './request';
  import { readReport, type ReportResult } from './vpn';

  interface Props {
    /** Whether the report is being read. */
    loading?: boolean;
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
    /** Called when a newer run has replaced the failed run. */
    onoutdated: () => void;
  }

  let {
    loading = $bindable(false),
    onloggedout,
    onfailed,
    onoutdated,
  }: Props = $props();

  let dialog = $state<HTMLDialogElement>();
  let textBox = $state<HTMLTextAreaElement>();
  let text = $state('');
  let copied = $state(false);

  let destroyed = false;
  onDestroy(() => {
    destroyed = true;
    loading = false;
  });

  export async function show() {
    if (loading) {
      return;
    }
    loading = true;
    let result: ReportResult;
    try {
      result = await readReport();
    } catch (failure) {
      if (!destroyed) {
        onfailed(failure as RequestFailure);
      }
      return;
    }

    if (destroyed) {
      return;
    }
    loading = false;
    if (result === 'logged_out') {
      onloggedout();
    } else if (result === 'outdated') {
      onoutdated();
    } else {
      text = result.report;
      copied = false;
      await tick();
      // browsers scroll to the cursor when the dialog opens
      textBox?.setSelectionRange(0, 0);
      dialog?.showModal();
      // browsers would focus `Close` because it comes first
      textBox?.focus();
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
    } catch {
      // selects the text and uses the old command because browsers only have `clipboard` on
      // https:// and localhost
      textBox?.select();
      copied = document.execCommand?.('copy') ?? false;
    }
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="report-title"
  class="m-auto w-full max-w-report rounded-field border border-line bg-page p-5 text-body text-ink"
>
  <div class="flex items-center justify-between">
    <h2 id="report-title" class="font-semibold">Report</h2>
    <!-- lines up the icon with the text box -->
    <button
      class="-my-3.75 -mr-3.75 cursor-pointer rounded-field p-3.75 text-soft hover:text-ink"
      aria-label="Close"
      title="Close"
      onclick={() => dialog?.close()}
    >
      <CloseIcon />
    </button>
  </div>
  <textarea
    bind:this={textBox}
    readonly
    rows={text.split('\n').length}
    aria-labelledby="report-title"
    class="mt-3 block max-h-report w-full resize-none overflow-auto rounded-field border border-line bg-field p-4 font-mono text-detail whitespace-pre"
    >{text}</textarea
  >
  <div class="mt-3 flex items-center justify-end gap-3">
    <p role="status" class="text-note text-soft">{copied ? 'Copied' : ''}</p>
    <button
      class="shrink-0 cursor-pointer rounded-field bg-main p-3.75 text-on-main"
      aria-label="Copy"
      title="Copy"
      onclick={copy}
    >
      <CopyIcon />
    </button>
  </div>
</dialog>
