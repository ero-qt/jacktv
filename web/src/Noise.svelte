<script lang="ts">
  import type { ClassValue } from 'svelte/elements';
  import { prefersReducedMotion } from 'svelte/motion';
  import { MediaQuery } from 'svelte/reactivity';

  interface Props {
    class: ClassValue;
    /** Stops at the current picture. */
    frozen?: boolean;
  }

  let { class: className, frozen = false }: Props = $props();

  const grainPixels = 3;
  // draws every 4th frame at 60 Hz
  const pictureMilliseconds = 65;
  // shares of the canvas height
  const band = { start: -0.4, cycle: 2.4, halfHeight: 0.18 };
  const bandMillisecondsPerRow = 9;
  const bandAlpha = 0.35;

  const darkMode = new MediaQuery('prefers-color-scheme: dark');

  let canvas: HTMLCanvasElement;

  $effect(() => {
    if (frozen) {
      return;
    }
    if (prefersReducedMotion.current) {
      // draws the still picture again when the text color changes
      darkMode.current;
      draw(0);
      return;
    }

    let drawnAt = 0;
    let frame = requestAnimationFrame(animate);

    function animate(time: number) {
      if (time - drawnAt >= pictureMilliseconds) {
        drawnAt = time;
        draw(time);
      }
      frame = requestAnimationFrame(animate);
    }

    return () => cancelAnimationFrame(frame);
  });

  function draw(time: number) {
    const context = canvas.getContext('2d');
    if (!context) {
      return;
    }

    const columns = Math.ceil(canvas.clientWidth / grainPixels);
    const rows = Math.ceil(canvas.clientHeight / grainPixels);
    // only on a change because setting a size allocates the canvas again
    if (canvas.width !== columns || canvas.height !== rows) {
      canvas.width = columns;
      canvas.height = rows;
    }

    const picture = context.createImageData(columns, rows);
    // starts above the canvas and leaves a pause below it before the next pass
    const bandRow =
      ((time / bandMillisecondsPerRow) % (rows * band.cycle)) +
      rows * band.start;

    for (let index = 0; index < columns * rows; index++) {
      const row = Math.floor(index / columns);
      const inBand = Math.abs(row - bandRow) < rows * band.halfHeight;
      const alpha = Math.random() * (inBand ? bandAlpha : 1);
      picture.data[index * 4 + 3] = alpha * 255;
    }
    context.putImageData(picture, 0, 0);

    // colors the grains and keeps their alpha
    context.globalCompositeOperation = 'source-in';
    context.fillStyle = getComputedStyle(canvas).color;
    context.fillRect(0, 0, columns, rows);
  }
</script>

<canvas
  bind:this={canvas}
  aria-hidden="true"
  class={[
    'pointer-events-none absolute inset-0 -z-10 size-full [image-rendering:pixelated]',
    className,
  ]}
></canvas>
