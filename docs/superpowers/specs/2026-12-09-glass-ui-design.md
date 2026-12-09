# Glass UI redesign (direction A)

**Why:** the user found the first UI "mid" and wants it to feel like a modern gamer app: translucent, no Windows frame, no sidebar, and a better speed visual than a plain gauge.

**Approaches shown:** A) floating dock + live speed trace; B) tabs in the top strip + packets moving along the signal path; a mix of the two. **User picked A.**

## Design

- **Window:** frameless (`decorations: false`), transparent with Windows acrylic, so the desktop blurs through. A dark tint (about 60%) over the glass keeps text readable on any wallpaper. The app draws a thin drag strip at the top with its own minimise and close buttons.
- **Navigation:** the sidebar goes. A floating pill dock, bottom centre, holds Test, Deep scan, Cleanup and Regions. The current screen gets the violet fill.
- **Home hero:** a large live number (Mbps), with a live trace under it. Amber ticks on the trace mark lag spikes, meaning a loaded ping at least 30 ms above the idle ping (the B/C grade line). To make that possible, the backend's progress events gain `ping_ms`. Ping, jitter, loss and lag grade sit in a column beside the trace. The signal path stays, made more compact, under the hero.
- **Surfaces:** glass panels (white at 4%, 8% hairline, 16 px radius) replace solid surfaces. Fonts (Chakra Petch for display, Barlow for body) and the status colours stay.
- **Other screens:** restyled through the shared tokens and glass panels; their layouts are unchanged.

**Left to the builder:** exact spacing, motion (one entrance per screen at most, and reduced motion respected), and a fallback when acrylic isn't available (the tint alone still reads as a dark glass panel).
