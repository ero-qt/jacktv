<script lang="ts">
  import type { Snippet } from 'svelte';

  import Noise from './Noise.svelte';
  import {
    hasFailed,
    stepDetail,
    stepTitle,
    type VpnStatus,
    type VpnStep,
  } from './vpn';

  interface Props {
    status: VpnStatus;
    /** Button in the row of the failed step. */
    failedAction: Snippet;
  }

  let { status, failedAction }: Props = $props();

  const noiseClasses = {
    waiting: 'opacity-noise-waiting',
    running: 'opacity-noise-box',
    done: 'opacity-0 transition-opacity duration-noise motion-reduce:transition-none',
    failed: 'opacity-0',
  };

  let runningMilliseconds = $state(0);
  let runningStep: VpnStep | undefined;
  let startedAt = 0;

  // runs before the page changes because a new step would otherwise show the time of the last one
  $effect.pre(() => {
    const step = status.steps.find(({ state }) => state === 'running');
    const previousStep = runningStep;
    runningStep = step;
    if (!step) {
      return;
    }

    // starts again after a smaller time than in the previous answer because only a new run sends one
    const sameStep =
      step.name === previousStep?.name &&
      step.milliseconds >= previousStep.milliseconds;

    const answerStart = performance.now() - step.milliseconds;
    // keeps the earlier start because the time would otherwise go back after a late answer
    startedAt = sameStep ? Math.min(startedAt, answerStart) : answerStart;

    let frame: number;
    count();

    function count() {
      runningMilliseconds = performance.now() - startedAt;
      frame = requestAnimationFrame(count);
    }

    return () => cancelAnimationFrame(frame);
  });

  function secondsText({ state, milliseconds }: VpnStep): string {
    const shown = state === 'running' ? runningMilliseconds : milliseconds;

    return `${(shown / 1000).toFixed(1)} s`;
  }
</script>

<ol
  class="mt-3 grid grid-cols-1 divide-y divide-line overflow-clip rounded-field border-2 border-line bg-field"
>
  {#each status.steps as step}
    <li
      data-failed={hasFailed(status, step) || undefined}
      class="group relative isolate flex items-center gap-2 px-4 py-2 data-failed:pr-2 data-failed:text-bad"
    >
      <div class="min-w-0 flex-1">
        <div class="flex items-baseline justify-between gap-3">
          <span
            class={[
              'text-label font-semibold',
              step.state === 'waiting' && 'opacity-waiting',
            ]}
          >
            {stepTitle(step)}
          </span>
          {#if step.state !== 'waiting' && !hasFailed(status, step)}
            <time class="text-note leading-none text-soft tabular-nums">
              {secondsText(step)}
            </time>
          {/if}
        </div>
        <p
          class={[
            'min-h-lh truncate text-detail group-data-failed:text-bad',
            step.state === 'done' ? 'text-good' : 'text-soft',
          ]}
        >
          {stepDetail(status, step)}
        </p>
      </div>
      {#if hasFailed(status, step)}
        {@render failedAction()}
      {/if}
      <Noise
        class={['mask-(image:--mask-noise-row)', noiseClasses[step.state]]}
        frozen={step.state === 'done'}
      />
    </li>
  {/each}
</ol>
