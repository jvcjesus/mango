<script lang="ts">
  import { rememberTool, route } from './router.svelte';
  import { toolPath } from './settingsNav';
  import type { Snippet } from 'svelte';

  let { tool, children, class: style = '' }: {
    tool: string; children: Snippet; class?: string;
  } = $props();
</script>

<a onclick={rememberTool} class={style} href="#{toolPath(route.path, route.query, tool)}" aria-haspopup="dialog">{@render children()}</a>
