<script lang="ts">
  import { logOut, type RequestFailure } from './account';

  interface Props {
    name: string;
    onloggedout: () => void;
    onfailed: (failure: RequestFailure) => void;
  }

  let { name, onloggedout, onfailed }: Props = $props();

  let running = $state(false);

  function leave() {
    running = true;
    logOut().then(onloggedout, onfailed);
  }
</script>

<h1 class="font-title text-title text-balance wrap-anywhere">
  Logged in as {name}
</h1>
<button
  class="mt-7 w-full cursor-pointer rounded-field bg-main px-5 py-3.25 font-semibold text-on-main disabled:cursor-default disabled:opacity-35"
  disabled={running}
  onclick={leave}
>
  Log out
</button>
