<script lang="ts">
  import "@fontsource/chakra-petch/500.css";
  import "@fontsource/chakra-petch/600.css";
  import "@fontsource/barlow/400.css";
  import "@fontsource/barlow/500.css";
  import "../app.css";
  import { page } from "$app/state";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { check, type Update } from "@tauri-apps/plugin-updater";
  import { invoke } from "@tauri-apps/api/core";
  import { goto } from "$app/navigation";
  let { children } = $props();

  let update = $state<Update | null>(null);
  let installing = $state(false);
  // Quiet check once per launch; offline or no release yet → nothing shown.
  check().then((u) => (update = u)).catch(() => {});
  async function install() {
    installing = true;
    try { await update?.downloadAndInstall(); } catch { installing = false; }
  }
  // Relaunched as admin from the Monitor page: go straight back there.
  invoke<boolean>("launched_for_monitor").then((m) => { if (m) goto("/monitor"); }).catch(() => {});
  const win = getCurrentWindow();
  const dock = [
    { href: "/", label: "Test" },
    { href: "/scan", label: "Deep scan" },
    { href: "/cleanup", label: "Cleanup" },
    { href: "/regions", label: "Regions" },
    { href: "/monitor", label: "Monitor" },
  ];
</script>

<header data-tauri-drag-region>
  <span class="brand" data-tauri-drag-region><img class="mark" src="/logo.svg" alt="" />Gamer Net Doctor</span>
  <div class="ctl">
    <button aria-label="Minimise" onclick={() => win.minimize()}>
      <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2 6h8" /></svg>
    </button>
    <button class="close" aria-label="Close" onclick={() => win.close()}>
      <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>
    </button>
  </div>
</header>

<main>
  {#if update}
    <div class="update glass" role="status">
      Version {update.version} is available.
      <button class="btn ghost small" onclick={install} disabled={installing}>{installing ? "Installing…" : "Install and restart"}</button>
    </div>
  {/if}
  {@render children()}
</main>

<nav class="dock" aria-label="Main">
  {#each dock as d}
    <a href={d.href} aria-current={page.url.pathname === d.href ? "page" : undefined}>{d.label}</a>
  {/each}
</nav>

<style>
  header { height: 44px; display: flex; align-items: center; justify-content: space-between; padding-left: 1.1rem; user-select: none; }
  .brand { display: flex; align-items: center; gap: 0.55rem; font-family: var(--display); font-weight: 600; font-size: 0.92rem; color: var(--muted); letter-spacing: 0.02em; }
  .mark { width: 18px; height: 18px; }
  .ctl { display: flex; height: 100%; }
  .ctl button { width: 46px; height: 100%; border: 0; background: transparent; color: var(--muted); display: grid; place-items: center; }
  .ctl button:hover { background: var(--surface-hi); color: var(--text); }
  .ctl .close:hover { background: #e81123; color: #fff; }
  .ctl svg { width: 12px; height: 12px; fill: none; stroke: currentColor; stroke-width: 1.2; }

  main { height: calc(100vh - 44px); overflow-y: auto; padding: 1.25rem 3rem 7rem; }
  main > :global(*) { max-width: 1000px; margin-inline: auto; }

  .dock {
    position: fixed; left: 50%; bottom: 1.25rem; transform: translateX(-50%);
    display: flex; gap: 0.25rem; padding: 0.35rem; border-radius: 999px;
    background: rgb(22 26 50 / 0.78); border: 1px solid var(--line);
    backdrop-filter: blur(18px); box-shadow: 0 12px 32px rgb(0 0 0 / 0.35);
  }
  .dock a {
    color: var(--muted); text-decoration: none; padding: 0.55rem 1.25rem; border-radius: 999px;
    font-family: var(--display); font-weight: 500; font-size: 0.95rem; transition: background 140ms, color 140ms;
  }
  .dock a:hover { color: var(--text); background: var(--surface-hi); }
  .dock a[aria-current="page"] { color: #fff; background: var(--action); }

  .update { display: flex; align-items: center; gap: 1rem; margin-bottom: 1.5rem; padding: 0.6rem 0.9rem; border-color: var(--action); }
  .small { padding: 0.35rem 0.9rem; font-size: 0.9rem; }
  @media (max-width: 760px) { main { padding: 1rem 1.25rem 7rem; } }
</style>
