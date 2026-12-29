<script lang="ts">
  import { loadStage, type Stage } from './stage';

  const reasons: Record<Stage, string> = {
    awaiting_code:
      'No setup code on this server. Run the install script again.',
    awaiting_owner: 'No password yet',
  };
</script>

<main class="grid gap-4 p-7">
  <h1 class="text-2xl font-semibold">jacktv setup</h1>
  <p class="text-xl" aria-live="polite">
    {#await loadStage() then stage}
      {reasons[stage]}
    {:catch}
      Can’t load the setup state. Reload the page.
    {/await}
  </p>
</main>
