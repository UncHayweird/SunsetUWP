# Series S: safe graphics

Build 70 lost the DirectX 12 device on a Series S at the first real frame of the setup screen
(no game files, cold shader cache, Mailbox with 7 buffers) and then showed purple forever. From
build 72 an early device loss switches to **safe graphics** by itself.

## What happens

1. The device is lost early: before any frame was presented, or before 600 frames (about 10 s
   in the game). The setup screen draws only when something changes, so there it must also be
   within 10 s of its first presented frame. Sunset writes
   `LocalState\sunset-safe-graphics.txt` (`state=wanted`, the reason, the stage, frames, build)
   and restarts itself. The setup screen says "Graphics problem. Restarting Sunset with safe
   graphics…" if it can still draw.
2. At the next start the host sees the file, sets `HORIZON_SAFE_RENDERER=1`,
   `HORIZON_GPU_CULL=0`, `HORIZON_TERRAIN_LATER=0`, `HORIZON_EARLY_FRAME=0` and
   `SUNSET_SAFE_GRAPHICS=1`, and writes `state=on`. output.txt says
   `Sunset safe graphics: on (the last start lost the graphics device: …)` and
   `Horizon renderer: safe graphics on: no GPU timer, …, Fifo with 2 frames ahead, HDR off, …`.
   `environment.txt` is applied afterwards, so it can change any of these.
3. Safe graphics stays on until it is cleared (below). The setup screen shows
   "Safe graphics is on."
4. If the device is lost early again once safe graphics was tried (safe graphics on, or the
   marker or `SUNSET_SAFE_GRAPHICS` there, even if `environment.txt` turned
   `HORIZON_SAFE_RENDERER` off again), the file says `state=failed`,
   `LocalState\sunset-graphics-failed.txt` is written, and there is no further restart. The setup
   screen shows "Sunset couldn't draw on this console, even with safe graphics." with
   (A) TRY NORMAL GRAPHICS and (B) QUIT. If nothing can be drawn at all, a system message box
   says the same; in the game, the box stays up and the game stops drawing.
5. If the file can't be written, Sunset doesn't restart (the next start wouldn't know); it
   rebuilds the renderer in place.

A device lost later than that (in a world, say) rebuilds the renderer in place, as before.

## Switches (one `NAME=value` a line in `LocalState\environment.txt`)

- `SUNSET_SAFE_GRAPHICS=0`: clears safe graphics (the host deletes the marker) and sets nothing.
  While the line is there, an early device loss doesn't restart or write the marker either: the
  renderer is rebuilt in place, as before build 72.
- `SUNSET_SAFE_GRAPHICS=1`: safe graphics on for every start, without a marker.
- `HORIZON_SAFE_KEEP=timer` (or `present`, `limits`, `features`, `hdr`, comma-separated): keeps
  that item normal under safe graphics, to find which one the console needs held back.
- `HORIZON_SIMULATE_DEVICE_LOSS=first-frame`: treats the first presented frame (setup screen or
  game) as a device loss, once per start, to test the whole fallback on a console that works.

## Clearing it

- On the "couldn't draw" screen: (A) TRY NORMAL GRAPHICS.
- Device Portal → File explorer → LocalState: delete `sunset-safe-graphics.txt`.
- Or put `SUNSET_SAFE_GRAPHICS=0` in `environment.txt`, start once, then remove the line.

## Files to send after a Series S test

`output.txt`, `output-before-restart.txt`, `sunset-safe-graphics.txt`,
`sunset-graphics-failed.txt` (if there is one) and `home\logs\latest.log`, all from LocalState.
