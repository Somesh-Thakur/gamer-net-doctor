<script lang="ts">
  import "@fontsource/chakra-petch/500.css";
  import "@fontsource/chakra-petch/600.css";
  import "@fontsource/barlow/400.css";
  import "@fontsource/barlow/500.css";
  import "../app.css";
  import { page } from "$app/state";
  import { check, type Update } from "@tauri-apps/plugin-updater";
  let { children } = $props();

  let update = $state<Update | null>(null);
  let installing = $state(false);
  // Quiet check once per launch; offline or no release yet → nothing shown.
  check().then((u) => (update = u)).catch(() => {});
  async function install() {
    installing = true;
    try { await update?.downloadAndInstall(); } catch { installing = false; }
  }
  const nav = [
    { href: "/", label: "Speed test" },
    { href: "/scan", label: "Deep scan" },
    { href: "/cleanup", label: "Pre-game cleanup" },
    { href: "/regions", label: "Game regions" },
  ];
</script>

<div class="shell">
  <nav aria-label="Main">
    <div class="brand">Gamer Net Doctor</div>
    {#each nav as n}
      <a href={n.href} aria-current={page.url.pathname === n.href ? "page" : undefined}>{n.label}</a>
    {/each}
  </nav>
  <main>
    {#if update}
      <div class="update" role="status">
        Version {update.version} is available.
        <button class="btn ghost small" onclick={install} disabled={installing}>{installing ? "Installing…" : "Install and restart"}</button>
      </div>
    {/if}
    {@render children()}
  </main>
</div>

<style>
  .shell { display: grid; grid-template-columns: 220px 1fr; min-height: 100vh; }
  nav { border-right: 1px solid var(--line); padding: 1.5rem 1rem; display: flex; flex-direction: column; gap: 0.25rem; }
  .brand { font-family: var(--display); font-weight: 600; font-size: 1.1rem; padding: 0 0.75rem 1.25rem; }
  a { color: var(--muted); text-decoration: none; padding: 0.55rem 0.75rem; border-radius: 8px; }
  a:hover { color: var(--text); background: var(--surface); }
  a[aria-current="page"] { color: var(--text); background: var(--surface); box-shadow: inset 3px 0 0 var(--action); }
  main { padding: 2.5rem 3rem; max-width: 980px; }
  .update { display: flex; align-items: center; gap: 1rem; margin-bottom: 1.5rem; padding: 0.6rem 0.9rem; border: 1px solid var(--action); border-radius: 10px; }
  .small { padding: 0.35rem 0.8rem; font-size: 0.9rem; }
  @media (max-width: 760px) {
    .shell { grid-template-columns: 1fr; }
    nav { flex-direction: row; flex-wrap: wrap; border-right: 0; border-bottom: 1px solid var(--line); }
    .brand { width: 100%; padding-bottom: 0.5rem; }
    main { padding: 1.5rem; }
  }
</style>
