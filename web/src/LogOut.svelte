<script lang="ts">
  import { logOut } from './account';
  import type { RequestFailure } from './request';

  interface Props {
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { onloggedout, onfailed }: Props = $props();

  let running = $state(false);

  function leave() {
    running = true;
    logOut().then(onloggedout, onfailed);
  }
</script>

<button
  class="cursor-pointer text-note text-soft disabled:cursor-default disabled:opacity-35"
  disabled={running}
  onclick={leave}
>
  Log out
</button>
