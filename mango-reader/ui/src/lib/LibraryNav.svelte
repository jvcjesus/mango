<script lang="ts">
  import { route } from './router.svelte';
  const current = $derived(route.path === '/shelf' ? 'shelf' : route.query.get('view') === 'review' ? 'review' : 'books');
</script>

<nav aria-label="Library views">
  <a class="btn pill" class:spot={current === 'books'} aria-current={current === 'books' ? 'page' : undefined} href="#/library">Komga books</a>
  <a class="btn pill" class:spot={current === 'review'} aria-current={current === 'review' ? 'page' : undefined} href="#/library?view=review">Check matches</a>
  <a class="btn pill" class:spot={current === 'shelf'} aria-current={current === 'shelf' ? 'page' : undefined} href="#/shelf">Source shelf</a>
</nav>

<style>
  nav { display: flex; gap: .4rem; flex-wrap: wrap; }
  a { font-size: .84rem; }
  @media (max-width: 520px) {
    nav { gap: .25rem; }
    a { font-size: .78rem; padding-inline: .55rem; }
  }
</style>
