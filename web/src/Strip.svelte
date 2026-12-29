<script lang="ts">
  let { finished }: { finished: number } = $props();

  const steps = 4;
  const colors = [
    'bg-bar-1',
    'bg-bar-2',
    'bg-bar-3',
    'bg-bar-4',
    'bg-bar-5',
    'bg-bar-6',
    'bg-bar-7',
  ];

  const lit = $derived(Math.floor((colors.length * finished) / steps));
  let litBefore = 0;
  const bars = $derived(
    colors.map((color, index) => ({
      color,
      lit: index < lit,
      order: index - litBefore,
    })),
  );

  // runs after the bars are drawn, so they still use the old count for their delay
  $effect(() => {
    litBefore = lit;
  });
</script>

<div aria-hidden="true" class="flex h-strip shrink-0 bg-field">
  {#each bars as bar}
    <div
      data-lit={bar.lit || undefined}
      style:--order={bar.order}
      class={[
        'flex-1 origin-left scale-x-0 transition-transform delay-bar duration-bar data-lit:scale-x-100 motion-reduce:transition-none',
        bar.color,
      ]}
    ></div>
  {/each}
</div>
