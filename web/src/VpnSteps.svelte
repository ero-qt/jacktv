<script lang="ts">
  import Noise from './Noise.svelte';
  import { hasFailed, stepDetail, stepTitle, type VpnStatus } from './vpn';

  let { status }: { status: VpnStatus } = $props();

  const noiseClasses = {
    waiting: 'opacity-noise-waiting',
    running: 'opacity-noise-box',
    done: 'opacity-0 transition-opacity duration-noise motion-reduce:transition-none',
    failed: 'opacity-0',
  };
</script>

<ol
  class="mt-7 grid grid-cols-1 divide-y divide-line overflow-clip rounded-field border-2 border-line bg-field"
>
  {#each status.steps as step}
    <li
      data-failed={hasFailed(status, step) || undefined}
      class="group relative isolate flex flex-col justify-center px-4 py-2 data-failed:text-bad"
    >
      <div class="flex items-baseline justify-between gap-3">
        <span
          class={[
            'text-label font-semibold',
            step.state === 'waiting' && 'opacity-waiting',
          ]}
        >
          {stepTitle(step)}
        </span>
        {#if step.state !== 'waiting'}
          <time class="text-note text-soft tabular-nums">
            {(step.milliseconds / 1000).toFixed(1)} s
          </time>
        {/if}
      </div>
      <p
        class="min-h-lh truncate text-detail text-soft group-data-failed:text-bad"
      >
        {stepDetail(status, step)}
      </p>
      <Noise
        class={['mask-(image:--mask-noise-row)', noiseClasses[step.state]]}
        frozen={step.state === 'done'}
      />
    </li>
  {/each}
</ol>
