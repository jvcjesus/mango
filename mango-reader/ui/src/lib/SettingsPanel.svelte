<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { closeTool } from './router.svelte';
  import type { Setting } from './settingsNav';
  import { confirmation } from './confirm.svelte';
  import Settings from '../routes/Settings.svelte';
  import Icon from './Icon.svelte';

  let { entry, origin }: { entry: Setting; origin: string } = $props();
  let panel: HTMLElement;
  let closeButton: HTMLButtonElement;
  onMount(() => {
    const overflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    closeButton.focus({ preventScroll: true });
    return () => { document.body.style.overflow = overflow; };
  });

  function keydown(e: KeyboardEvent) {
    if (confirmation.current || e.defaultPrevented) return;
    if (e.key === 'Escape') {
      if (panel.querySelector('.modal-backdrop')) return;
      e.preventDefault();
      closeTool();
    } else if (e.key === 'Tab') {
      const elements = Array.from(panel.querySelectorAll<HTMLElement>(
        'button:enabled, a[href], input:enabled, select:enabled, textarea:enabled, summary, [tabindex="0"]'
      )).filter(node => node.getClientRects().length);
      const first = elements[0], last = elements.at(-1);
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last?.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first?.focus();
      }
    }
  }
  $effect(() => {
    if (!confirmation.current && panel) {
      void tick().then(() => {
        if (document.activeElement === document.body) closeButton?.focus({preventScroll: true});
      });
    }
  });
</script>

<div class="shade">
  <div class="side" role="dialog" tabindex="-1" aria-modal="true" aria-labelledby="panel-heading" bind:this={panel}
    inert={!!confirmation.current} onkeydown={keydown}>
    <header>
      <button class="btn" bind:this={closeButton} onclick={closeTool}><Icon name="back" size={16} /> Back to {origin}</button>
      <h2 class="display" id="panel-heading">{entry.label}</h2>
    </header>
    <div class="body"><Settings section={entry.key} /></div>
  </div>
</div>

<style>
  .shade { position: fixed; inset: 0; background: rgb(0 0 0 / .38); z-index: 55; display: flex; justify-content: end; }
  .side { width: min(100%, 64rem); overflow: auto; overscroll-behavior: contain; background: var(--paper); color: var(--ink); border-inline-start: 3px solid var(--ink); }
  header { display: flex; flex-wrap: wrap; align-items: center; gap: .7rem 1.2rem; position: sticky; top: 0; z-index: 5; background: var(--paper); border-bottom: 2px solid var(--line); padding: calc(1rem + var(--safe-top)) var(--gutter) 1rem; }
  h2 { margin: 0; font-size: 1.2rem; }
  .body { padding: 1.2rem var(--gutter) calc(2rem + var(--safe-bottom)); }
  @media(max-width: 760px) { .side { border: 0; } }
</style>
