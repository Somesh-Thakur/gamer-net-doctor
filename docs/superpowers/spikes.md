# Task 0 spike results (2026-12-09)

- **Cloudflare speed endpoints:** Cloudflare documents `speed.cloudflare.com/__down` and `/__up` as public measurement endpoints that accept cross-origin requests from any origin (https://developers.cloudflare.com/network-quality/reference/measurement-endpoints/). No third-party-use clause found either way. **Chosen:** use Cloudflare; keep M-Lab NDT7 as documented fallback if Cloudflare objects or rate-limits.
- **Steam SDR relays answer ICMP:** yes. ams 220 ms, atl 255 ms, bom2 32 ms from India test PC. **Chosen:** plain ICMP via IcmpSendEcho. Some regions (China partner pops) have no `relays` — skip those.
- **SDR config shape:** `{ "pops": { "<code>": { "desc": "...", "relays": [ { "ipv4": "...", "port_range": [a, b] } ] } } }`.
- **WLAN + Location:** test PC (build 26300) has Location = Allow and `netsh wlan show interfaces` returns full data (RSSI −50, channel 124, 5 GHz). Location-off case not tested (would change the user's settings). **Chosen:** treat `ERROR_ACCESS_DENIED` (5) from `WlanQueryInterface`/`WlanGetNetworkBssList` as `NoLocationAccess`, and also treat an empty SSID on a connected interface the same way.
