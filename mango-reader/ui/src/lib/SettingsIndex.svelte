<script lang="ts">
  import { onMount } from 'svelte';
  import { session } from './session.svelte';
  import { go } from './router.svelte';
  import { settingsGroups } from './settingsNav';
  import { version } from './version.svelte';

  let { active }: { active: string } = $props();
  let query = $state('');
  const groups = $derived(settingsGroups(session.admin, query));
  let rail: HTMLElement;
  onMount(() => {
    const current = rail.querySelector<HTMLElement>('[aria-current]');
    if (current && current.offsetTop > rail.clientHeight - 60) rail.scrollTop = current.offsetTop - rail.clientHeight / 2;
  });
</script>

<nav aria-label="Settings sections">
  <select aria-label="Choose settings section" value={active} onchange={(e) => go('/settings/' + e.currentTarget.value)}>
    {#each settingsGroups(session.admin) as group}
      <optgroup label={group.group}>
        {#each group.items as entry}<option value={entry.key}>{entry.label}</option>{/each}
      </optgroup>
    {/each}
  </select>
  <div class="desktop">
    <input type="search" bind:value={query} placeholder="Find a setting" aria-label="Find a setting" />
    <div class="rail" bind:this={rail}>
      {#each groups as group}
        <h3>{group.group}</h3>
        {#each group.items as entry}
          <a href="#/settings/{entry.key}" aria-current={active === entry.key ? 'page' : undefined}>
            {entry.label}
            {#if entry.key === 'about' && version.info?.updateAvailable}<small>New</small>{/if}
          </a>
        {/each}
      {:else}<p>No matching settings.</p>{/each}
    </div>
  </div>
</nav>

<style>
  nav { position: sticky; top: 5rem; min-width: 0; }
  .rail { position: relative; max-height: calc(100dvh - 10rem); overflow-y: auto; padding: .15rem; }
  a { display: flex; align-items: center; justify-content: space-between; padding: .6rem .75rem; font-size: .95rem; border-radius: .5rem; font-weight: 650; }
  a:hover { background: var(--surface); }
  a[aria-current] { color: var(--paper); background: var(--ink); }
  h3 { font-size: .74rem; color: var(--muted); text-transform: uppercase; letter-spacing: .09em; margin: 1.15rem .72rem .3rem; }
  input, select { background: var(--surface); color: var(--ink); border: 1px solid var(--line); padding: .75rem; border-radius: .65rem; width: 100%; font: inherit; }
  select { display: none; }
  @media (max-width: 760px) {
    nav { position: static; }
    select { display: block; }
    .desktop { display: none; }
  }
</style>
