<script lang="ts">
  import { route } from './router.svelte';
  import { session } from './session.svelte';
</script>

<nav class="collection-nav" aria-label="Catalog views">
  {#each [['/lists', 'Tracked titles'], ['/releases', 'Releases']] as tab}
    <a href="#{tab[0]}" class="btn pill" class:spot={route.path === tab[0]} aria-current={route.path === tab[0] ? 'page' : undefined}>{tab[1]}</a>
  {/each}
  {#if session.admin}<a href="#/settings/trackers" class="btn pill">Manage trackers</a>{/if}
</nav>

<style>
  nav { display: flex; flex-wrap: wrap; gap: .4rem; }
  a { font-size: .84rem; }
</style>
