# Xbox port: status and decisions

Last updated: 2026-12-16 (build 55: Java 25 runs inside Sunset on the console, the Java spike passed. Build 54, the first release, passed on the console. Build 53 passed on the console: Microsoft sign-in on the launcher page, kept sealed across restarts, the session handed to the game; phase 5 is done. Build 52 passed on the console: Big Nukes' crash was a colour-format mismatch under the "vanilla_horizon" shader pack, not memory. Build 51: mods' config and data files written on the console, Flair with a controller, no mod buttons on the launcher, memory and crash log. Earlier, 2026-12-14: build 24's suspend test: the console ends a suspended Sunset by its own rule, not for memory: 1668 of 5120 MiB used, no limit change, the next start says the last run was terminated by the system; the world is saved on suspend, so coming back starts afresh with nothing lost. Build 25 drops Horizon's boot screen on Xbox for the splash colour. Earlier: build 23 saves inside the suspend event; build 21's first start reaches the world with the six cores at 1.0 to 1.5 s; the Xbox Store looked into).

## Where things stand

| Phase | State |
|---|---|
| 0: CI pipeline and hardware spike | **Done.** Ran on an Xbox Series X on 2026-12-12; everything worked ([results](#phase-0-results-xbox-series-x)). |
| 1: Horizon builds for UWP | **Done.** xbox-horizon build 2 (commit `57244b6`) links, passes the strict import audit (20 DLLs at start-up, none outside the list except `ProcessPrng`, which phase 0 confirmed, and ntdll), and packs a signed 64 MB `.appx`. Build 1 had three start-up imports outside the list (see "Run 1's audit findings" below). |
| 2: CoreWindow host inside Horizon | **Done.** Build 4 on the Series X: window, DirectX 12 (HDR10, 1920x1080), text, keyboard (Esc) and controller (gilrs sees "Xbox One Game Controller"; A closes the screen) all work. The mouse sends nothing at all, and a UWP app cannot turn it on (see "Phase 3 console test 4"). |
| 3: Playable on Xbox | **Done.** Build 7 on the Series X: no crash, worlds created and played (an Amplified world too) at a steady 60 fps with VSync, controller play, clean exit (see "Phase 3 console test 3"). Builds 5 and 6 found and fixed the text boxes and the audio-thread crash. |
| 4: Sound | **Done.** Build 7: the user heard music and sounds (WASAPI through the patched cpal). |
| 5: Online sign-in (optional) | **Done.** Build 53 on the Series X: sign-in, PLAY signed in, back to the launcher still signed in, sign-out all worked. Approved by Mojang (the user, 2026-12-15); the port's own Azure app's client ID is `0f97f63e-7782-4a3c-9eff-f1faa62803af` (a public client ID, not a secret). Sign-in on the launcher page, the session handed to the game run ([build 53](#build-53-microsoft-sign-in-phase-5-2026-12-16)). |
| 6: Game files made on the console | **Under way.** Sign-in doesn't make the game files; a quarter of them need horizon-prepare's Java exporters. The Java spike ([JAVA-SPIKE.md](JAVA-SPIKE.md)) passed on the console in build 55: Java 25 runs inside Sunset's process. Build 56, the prepare probe ([CONSOLE-PREPARE.md](CONSOLE-PREPARE.md)), passed on the console: ownership, the download from Mojang, horizon-prepare's import, and Mojang's bootstraps and data generator in one Java, in 40 s. Build 57 adds the asset download (sounds, fonts, languages, panorama, built-in packs) and horizon-prepare's import of it: passed on the console (5119 files, 474 MB in 24 s). The `commands.json` difference is the `/jfr` command, missing because the runtime has no `jdk.jfr`; build 58 adds it. Build 58 runs horizon-prepare whole on the console, its Java in the app's own process, and compares every file with the PC's; CI run 58 passed (javac with `--release 25` works in the cut-down runtime; 412 exporter sources packed). On the console it stopped at the start: the Xbox refused `fs::canonicalize` on the prepare folder. Build 59 falls back to the absolute path there, and gives the two exporters that load vanilla's data pack its files outside the jar, so Java needs no real-path lookup; see [CONSOLE-PREPARE.md](CONSOLE-PREPARE.md) CI run 59 passed. On the console, horizon-prepare ran up to compiling its exporters, where javac stopped with exit 3; build 61 compiles without `--release` (its close of `ct.sym` looks up a real path, which the console refuses) and reports javac's words and file checks if it still fails. Build 60 was cancelled for it. On the console, build 61 got past exit 3: javac ran but saw no file in any folder, because it checks each folder's real path, which the console refuses. Build 62 lists the folders in the Java host instead; see [CONSOLE-PREPARE.md](CONSOLE-PREPARE.md). **Build 62 ran horizon-prepare whole on the console in 67 s**: 28021 files the same as the PC's, 148 different (the 40 named are translations Mojang updated since the PC's copy). Build 63 named the rest by folder and **passed on the console**: the other differences are newer Mojang translations and files whose order or Java class names change from run to run. Build 64 adds the first start with no game files (sign in, download, prepare, restart into the launcher) and START FRESH TEST. On the console, START FRESH TEST couldn't move the open game files (Access is denied); the fix has the host move them at the next start instead. Build 65 was dispatched before that commit reached GitHub and still had the old move; build 66 has the fix. **Build 66 passed on the console:** START FRESH TEST set the files aside, the setup screen appeared and made them, and Sunset restarted into a working launcher and game; its setup run's output was overwritten by the restart, so build 67 keeps a restarted run's output as `output-before-restart.txt` to see the setup's steps and timing (CI run 68 passed; optional console test). Next: INSTALL for native mods ([MOD-INSTALL.md](MOD-INSTALL.md)): BROWSE's INSTALL shows a QR code for a GitHub request; the owner's request builds the mod in; the launcher offers a new instance with it on; built-in mods can be switched off per instance. CI run 69 builds it and passed. **INSTALL passed on the console and the phone (build 70):** a phone request (issue #1, allthearcanistgear) built it in, the issue got its install comment and closed, the mod was added to `xbox/mod-builds.txt`, and after the update the launcher offered a new instance with it on, while the other instances kept it off. (The repository's Issues had to be switched on first; see [MOD-INSTALL.md](MOD-INSTALL.md).) Next: WebAssembly mods (registry mods like Jade that hold a `mod.wasm`). Build 71 adds them (Pulley interpreter on the console, the wasm standard library in the package, a cache the app can open, a confirm before a code mod installs) and a NATIVE tab in BROWSE: CI run 71 passed. On the console the install UI worked; the cache folder was refused and Jade was refused over clipboard imports (fixed in c8a7987). Build 73 failed (unsafe code in the render crate, and the lock file not put back when every mod was dropped); build 74 (`bc9cd10`) passed CI; on the console the Series X refused AppleSkin+ and Jade (a call from a newer Horizon) and the Series S lost its device behind the loading screen, which had no safe-graphics hook. Build 76 (`d24a3b5`) fixes both and passed CI; console test next. A Series S (build 70) loses the graphics device at the first frame of the setup screen (endless purple screen); HDR is off on that console, yet Sunset chose HDR10. |

## Goal (from the user, 2026-12-12)

A faster way to play Java Edition on an Xbox in Dev Mode than the Bandit Launcher. Bandit runs
real Java Minecraft in an embedded JVM and translates OpenGL to Direct3D 12 through Mesa. Horizon
is native Rust that draws with Direct3D 12 directly, so it should reach higher frame rates.
The user's console is an **Xbox Series X**, so that is the first target. Xbox One and Series S come after.
Since 2026-12-16 the README says Sunset **may work** on a Series S and an Xbox One but is
**untested and unverified** there; the user means to try it on their partner's console.

What this port gives up compared with Bandit: Java mods (Fabric, Forge) can't run, because there
is no JVM. Horizon has its own mods, native and wasm. The game data is also prepared on a PC
(see "Game data" below), not downloaded on the console.

## Sign-in and downloads (user decision, 2026-12-12)

The user wants sign-in, and wants the game files downloaded from Mojang, as Bandit does. Ground
rule 3 is met by design: the port uses its own Azure app, never Horizon's client ID. Steps are in
[AZURE-SETUP.md](AZURE-SETUP.md); the app is registered and Mojang approved it (client ID in the table above). Ground rule 2 is amended:

- Game files may be downloaded **only** from Mojang's own servers.
- Only after sign-in has confirmed that the account owns Java Edition.
- Only onto the user's own PC or console.
- Still never into this repo, a CI artifact or the package.

This is phase 5 work: sign-in is in build 53 (see below). Downloading the game files on the console is not: preparing them needs Java, which the console can't run, so they are still prepared on a PC.

## Game data

Horizon's `horizon-prepare` runs Mojang's own data generator and about 15 Java exporters in up
to 5 JVMs, so it can't run on the console. Preparation stays on the PC, using the user's own
Minecraft install, once per Horizon version. The prepared folder is about 625 MB and has no
machine-specific paths. The plan for phase 3 is for CI to build a desktop `horizon-prepare.exe`
from the same commit as the Xbox package, so the two always match. Downloading the files on the
console, as Bandit does, would need ground rules 2 and 3 changed, plus your own Azure app and
Mojang's approval. It would also still need the Java preparation step.

**What phase 3 does (2026-12-12):** the user already has Horizon's own launcher, which signs
in and prepares the game files on the PC. They zip its prepared folder
(`%APPDATA%\horizon-launcher\versions\<version>\.local\horizon-client\26.3`) and upload it.
The latest upstream `main` (`db81395`) and this port's base (`0d80655`) both write layout
`schema` 7, `OUTPUT_VERSION` 5, and the game checks only that `horizon-resources.json` is there
and parses, so a current nightly's files fit. If the loader rejects them, sync `horizon/` to the
nightly's commit. Device Portal's file explorer unpacks an uploaded zip into a folder named
after it. The host uses `LocalState\resources` if it holds `horizon-resources.json`, or else the
one other LocalState folder that does (such as `26.3`), and moves nothing. (Builds 4 to 15 had a
zip unpacker in `xbox/uwp-host/src/game_files.rs`; it never ran, and was removed after build 15.)

**The original plan (before the user offered the launcher):** the player
zips the prepared folder on the PC (Windows' "Send to, Compressed folder") and uploads that
one file with Device Portal's file explorer to the app's LocalState as `resources.zip`. At its
next start the game unpacks it into `LocalState\resources` and deletes the zip. If Device
Portal can't take a file that big, a small PowerShell script can upload the folder file by file
through Device Portal's REST API instead.

## Source

- The handoff's snapshot `e140ea091018715d4688e529c0735cab361294c7` is **not** in the upstream repository.
  As the handoff says, work continues from the newest upstream `main`: currently
  `0d806559d613565b3aeca564fd2e94c311c2078b` (2026-12-11). The handoff's file:line references
  will have drifted and get re-checked as each phase touches them.
- **Prepared game data must come from the same commit as the Xbox build.** When phase 1 has a
  working build, run `horizon-prepare` from that exact commit on the PC, not from an older install.
- Upstream pins Rust **1.99.1** (`tools/ci/rust-version`), wgpu **30.0.1**, windows **0.62.2**. The
  spike uses the same versions.

## Decisions made here (beyond the handoff)

- **Repository layout: Horizon in `horizon/`, as a squashed subtree.** Upstream has more than 52,000
  commits, so merging its full history would make every clone and push heavy. Instead,
  `git subtree add --squash` brought in one commit holding upstream `0d80655`, under `horizon/`.
  Newer upstream versions come in the same way:
  `git subtree pull --prefix=horizon https://github.com/horizon-rust/horizon <ref> --squash`.
  Upstream's 34 workflows sit in `horizon/.github/`, where GitHub doesn't run them, so they can't
  use up this repo's Actions minutes. Every port change inside `horizon/` is listed in
  [UPSTREAM-CHANGES.md](UPSTREAM-CHANGES.md), which serves as the LGPL's "prominent notice" of
  modification.
- **The wgpu-hal changes** are `SurfaceTarget::CoreWindow` plus `CreateSwapChainForCoreWindow`
  (commit "wgpu-hal DX12: add a CoreWindow surface for UWP"), and, on UWP targets only, skipping
  the setupapi.dll lookup for the adapter's PCI bus id. The CI import audit flagged setupapi as a
  start-up import outside the supported-API list. They're applied to `horizon/third_party/wgpu-hal`,
  which the spike now uses too. They're also kept as `xbox/patches/wgpu-hal-uwp.patch`, checked
  to apply cleanly to upstream `0d80655`.
- **Import audit is strict.** CI fails if the exe statically imports a function outside the
  App Certification Kit's supported-API list, because the console may refuse to load such an exe.
  ntdll's native API (used by Rust's std and by mio) is the exception: every Windows has it.
  Delay-loaded DLLs are reported but allowed. They only matter if the code calls them.
  Functions outside the list that the phase 0 test found on the console (`CONFIRMED` in
  `xbox/tools/check_imports.py`, such as `ProcessPrng`, which Rust's std uses for random numbers)
  are reported but allowed too.
- **Run 1's audit findings (fixed for run 2).** wasmtime imported `AddVectoredContinueHandler` and
  `RemoveVectoredContinueHandler`: the patched copy in `horizon/third_party/wasmtime` looks them up
  at run time on UWP instead. horizon-threads imported `GetActiveProcessorGroupCount`: UWP builds
  skip that call. `ProcessPrng` was confirmed by the phase 0 test, so the audit allows it.
- **C runtime: the normal UWP one.** The exe links the store CRT (`vcruntime140_app.dll` plus the OS's
  UCRT). That DLL comes from the `Microsoft.VCLibs.140.00` framework package, which every build
  artifact includes under `Dependencies/x64`. The static CRT (`+crt-static`) isn't used: MSVC ships
  no store build of it.
- **Build environment: no `vcvarsall x64 uwp` around cargo.** That would link the build scripts
  against the store CRT too, and they couldn't run on the build machine. Instead the exe alone gets
  `/LIBPATH:<MSVC>\lib\x64\store` (from `xbox/spike/build.rs`), which the linker searches before
  `LIB`. For phase 1's C code (mimalloc, ring), the UWP defines go in through
  `CFLAGS_x86_64-uwp-windows-msvc`.
- **Delay-loading.** DLLs that might be missing on the console (user32, gdi32, ole32, advapi32,
  shell32, ws2_32, d3d12, dxgi and others; see `build.rs`) are delay-loaded. A missing one then fails
  only the call that needs it, instead of stopping the exe from starting with no report.
- **Package format `.appx`**, version `0.1.<run number>.0`, so each build installs over the last.
  It's signed with a new self-signed certificate each run. Adding the repository secrets
  `XBOX_SIGNING_PFX_BASE64` and `XBOX_SIGNING_PFX_PASSWORD` makes every build use one certificate.
- **Package identity** `UnofficialHorizonXboxPort.Spike`, display name "Horizon port spike
  (unofficial)", publisher `CN=UnofficialHorizonXboxPort`, and plain generated images (rule 5).
  The game's package is `UnofficialHorizonXboxPort.Game` (see the phase 2 design below).

## Build 57: the asset download (2026-12-18, passed on the console)

CI run 57 (commit `6267804`) passed. On the console, PREPARE TEST finished in 67 s:

| Step | Result |
|---|---|
| Jars and libraries | 67 files, 184 MB (already checked in build 56) |
| Asset download | 5119 files, 474 MB, in 24 s, each checked by size and SHA-1 |
| horizon-prepare import of the assets | 11 s: sounds 4962 files (377.3 MB), panorama 7, fonts 5, built-in packs 2, languages 143 |
| Java | Started in 215 ms; server bootstrap 9.8 s, client 6.8 s, data generator 9.0 s |
| `registries.json` | The same as the PC's |
| `commands.json` | 423 bytes shorter: the PC's has the `/jfr` command, the console's doesn't |
| Memory | App peak 1751 MiB of 5120 |

**Why `commands.json` differs:** vanilla registers `/jfr` only when the Java it runs on has the
`jdk.jfr` module (Java Flight Recorder). The console's runtime is cut down with jlink and left
`jdk.jfr` out. Build 58 adds `jdk.jfr` to the runtime, so the console makes the same
`commands.json` as the PC. Nothing else differs before that point.

## Build 56: the prepare probe (2026-12-17, passed on the console)

What it does is in [CONSOLE-PREPARE.md](CONSOLE-PREPARE.md#build-56-what-prepare-test-does). The
Java spike's code moved out of the host into `sunset-launcher` (`java_vm`, `mojang`, `probe`)
and `xbox/prepare-java`; the spike itself is gone. Made with `java=true`. An adversarial review
before the build found two defects, both fixed: the button showed in builds without Java (and
would have downloaded everything before failing), and a forgotten sign-in still showed as signed
in.

CI run 56 (`517631b`, `java=true`, the usual native mods) passed: the package holds the jlinked
Temurin 25 runtime and `sunset-prepare.jar`, and the Java import audit flags the same calls as
build 55, which ran on the console.

On the console (2026-12-18), PREPARE TEST finished in 40 s:

| Step | Result |
|---|---|
| Ownership | Confirmed with Microsoft and the Minecraft services |
| Download | 67 files, 184 MB, from Mojang, each checked by SHA-1 |
| horizon-prepare import | Passed: client 11383 classes, server 7762; 39 server and 64 client libraries |
| Java start | 215 ms; 6 processors; 2048 MiB heap limit |
| Server bootstrap | 8.5 s, 95 registries |
| Client bootstrap | 6.3 s, 95 registries, 361 entity model layers; no native libraries needed |
| Data generator `--reports` | 9.7 s, 1666 files; it didn't end the app and left no threads |
| `registries.json` | The same as the PC's |
| `commands.json` | Different from the PC's (583169 bytes); build 57 found why (no `jdk.jfr`) |
| Class loaders | 27781 classes unloaded after the three steps: each side's loader is freed |
| Memory | App peak 1572 MiB of 5120; the Java heap's peak about 410 MiB |

So the fallback (one Java start per app start) isn't needed: one virtual machine runs every side
in its own class loader, one after another.

## Build 55: the Java spike (2026-12-16, passed on the console)

CI run 55 (commit `cf97b9f`) is a `java_spike` build ([JAVA-SPIKE.md](JAVA-SPIKE.md)) with the same
52 mods as build 53. The import audit of the runtime's DLLs (a report, not a gate):

- **`jvm.dll`:** every system function it imports at start-up is on the console's list. The rest
  are the packaged desktop C runtime, which the host loads first.
- **`java.dll`** imports four functions the list doesn't name: `GetUserNameW`, `GetGeoInfoA`,
  `SHGetKnownFolderPath` and `GetFileVersionInfoSizeW`. If the console lacks one, `java.dll` won't
  load and the virtual machine stops starting with a message saying so.
- **Other DLLs:** a few more unlisted functions, in modules the test may not load (`MessageBoxA`
  and `InitCommonControlsEx` in one, `AccessCheck` and stream lookups in nio's). Delay-loaded
  network helpers load only on first call.

Console test (the user, 2026-12-17): **Java runs inside Sunset on the Series X.** The first
launcher run loaded the runtime's C runtime and `jvm.dll` (32 ms), then `java.dll`, `zip.dll`,
`net.dll`, `nio.dll` and `jimage.dll` all loaded, so the four unlisted functions are on the
console. Temurin 25.0.5.1+2 started in 416 ms, with G1, a 1536 MiB heap and the JIT's code heaps
(the `codeGeneration` capability is enough for HotSpot). Every check passed:

| Check | Result |
|---|---|
| JIT | 5 rounds, 46-67 ms each |
| Threads | 8 threads hashed 2048 MiB in 993 ms |
| Memory | 819 MiB held, 0 MiB after a collection; the app's peak was 1123 MiB of 5120 MiB, beside the launcher |
| Files | written and read back in LocalState |
| Jars | the program's jar read |
| HTTPS | Mojang's version list, status 200, 282782 bytes, in 1.8 s |

`Spike.run` returned after 3.6 s, and the virtual machine ended cleanly (0) in 300 ms. The launcher
ran on beside it, and the run ended by itself. Notes for the real exporters:

- **Processors:** Java sees 8, and the app gets 6, so the exporters' VM should get
  `-XX:ActiveProcessorCount=6`.
- **`java.io.tmpdir`:** it must exist before the VM starts (a warning here).
- **Compressed class space:** HotSpot's first tries at placing it near the heap failed (`VirtualAlloc`
  error 487, address in use), and it placed it elsewhere. This is normal.


## Build 54: the first public release (2026-12-16, passed on the console)

CI run 54 (commit `ddfea1e`) was the first `release` build: no native mods, the licence folder in
the package and the download, and the draft GitHub release `build-54` with `Sunset-build-54.zip`.
The user installed it on the console: "54 works good".

- **VCLibs:** Visual Studio 2022's distributable code list ("Side-loading of Universal Windows
  Apps") lets an app ship `Microsoft.VCLibs.[arch].14.00.appx` unmodified with a UWP app meant to
  be sideloaded, so the zip may carry it.
- **Publishing:** these sessions may not create, edit or publish releases through the API (the
  workflow's own token creates the draft). The owner publishes it on GitHub: Releases, `build-54`,
  edit, Publish release.

## Build 53: Microsoft sign-in (phase 5, 2026-12-16, passed on the console)

The launcher page's PLAY tab has an account card. SIGN IN shows microsoft.com/link and a code;
the player types it on a phone or PC while Sunset stays in front (the console ends a suspended
Sunset, which would stop the wait). Then the same steps as Horizon's PC launcher: Xbox Live, XSTS,
the Minecraft token (`launcher/login`, else `login_with_xbox`), ownership of Java Edition, the
profile. An account that doesn't own the game isn't kept. The client ID is the port's own
(`0f97f63e-...`), a constant in `xbox/sunset-launcher/src/account.rs`, never read from the
environment; Microsoft answered a device-code request for it on 2026-12-16 (no sign-in made).

- **Kept:** `LocalState\account\account.json` (name and UUID) and `sign-in.bin`, the tokens sealed
  for the console's user by Windows' data protection (`LOCAL=user`), so a copy of LocalState
  taken off the console (through Device Portal, say) can't use them; code run as the console's
  user still could. Sealing and unsealing work on the console (build 53). If sealing fails, the
  card says so and the sign-in lasts until the game starts.
- **PLAY:** renews the Minecraft token when it has under an hour left (it lasts a day; the game
  can't renew it), then writes `LocalState\session.json`. The host passes it to the game run as
  `--session-file`; the game reads it once and deletes it, and refuses it after two minutes. A
  launcher run deletes a leftover one. Signed out, the game plays offline as before.
- **Logs** say "signed in", "signed out", "the game plays signed in" and errors with status codes;
  never a token, the code or the name.
- **Worlds made offline:** signing in changes the player from the instance's `Player#####` to the
  account. Inventories load (singleplayer player data), but pets and other things owned by the old
  offline player stay owned by it.
- **Sign out** forgets the account on the console. Microsoft keeps listing the app under the
  account's consents (account.live.com/consent/Manage) until the player removes it there.

CI run 53 (commit `2b545ac`) built the same 52 mods as build 52, and the sign-in code built for
the console without warnings.

Console test (the user, 2026-12-16): "Everything worked flawlessly": signing in with the code,
PLAY signed in, quitting back to the launcher still signed in and playing again, and signing out.
The logs agree: the launcher run after the game says "signed in" (the sealed sign-in was kept
across the restart), and the game run drew the account's own skin, so the session reached it. No
token, code or name appears in either log.

## Build 52: Big Nukes' crash found and fixed (2026-12-16, passed on the console)

Build 51's crash log found the cause of Big Nukes "using too much RAM", and it isn't memory: the game
run peaked at about 3.9 of 5 GiB. Both crashed runs stopped on the first frame after
`/bignukes blast` with a wgpu validation panic: the mushroom clouds' pipeline was built for
`Bgra8Unorm`, the pass it drew in was `Rgba16Float`. The world was in a float frame because the
"vanilla_horizon" shader pack (a 0.2 pack) was on, and Horizon's `world_drawn` hook told mods the
8-bit format the frame is finished in later, not the world's own. Horizon now passes the world
target's format. This is an upstream bug: a PC with that pack would crash the same way.

CI run 52 (commit `471305a`) built the same 52 mods as build 51, with all eight mod fixes.
It passed on the console: Big Nukes' blasts and clouds under the "vanilla_horizon" shader pack, no
mod buttons on the launcher page, Flair used with the controller alone (B and Start close it), and
`LocalState\game\config\voice_chat-client.toml` written. So build 51's mod files and Flair fixes
passed too. Next: phase 5, online sign-in.

Also from build 51's logs:

- The port's winx fallback works on the console: mods' folders are listed and written.
- The run-state file kept the crashed run's output, and the next start said the game panicked.
- "Mod settings snapshot omissions ... minimap ... cache" is harmless: the snapshot reads only a
  mod's files, and `cache` is a folder. A PC run logs the same.

## Build 51: mod files, Flair with a controller, memory log (2026-12-16)

CI run 51 (commit `8660ebd`) built the same 52 mods as build 50, Flair's and the minimap's
fixes included; Living Hands (no 26.3 version) and Trailgrid Maps (same modules as the minimap)
are left out. Waiting for the console test.

Build 50 (52 mods) passed on the console: every mod worked, and Learn or Die's jar downloaded on
PLAY. The user found three problems, and the logs a fourth:

- **Buttons on the launcher.** Flair's button and the minimap's Map caches drew over the launcher
  page (Map caches on the HOME tab). The launcher run's main menu now has the screen id
  `sunset_launcher`, not `title`, and Flair's fix leaves its button off it. Both stay on the game's
  own title screen, where they act on the instance's folder.
- **Flair ignored the controller**, which went on moving the screen behind it. Flair draws its
  own screen and registered nothing for the controller. Horizon gains `widgets::mod_overlay()`:
  while a mod says its overlay is open, the controller sees only that overlay's targets, and B and
  Start close it instead of acting on the screen behind. Flair's fix registers its tabs, cards,
  buttons, scrolling and close, and the minimap's Map caches stands down while it is open.
- **"Access is denied" on mods' files** (in the logs, not seen by the user): the console refuses
  `GetFinalPathNameByHandleW` even for LocalState, and cap-std asks for it to list a folder and to
  rename, remove or create in one. So voice_chat's and Iron Furnaces' config files were never
  written, and mods' saved data (Eternity World Map's regions and waypoints, and others) was not
  kept. The port's copy of winx rebuilds the path from the folder's name on its volume under
  LocalState and checks it is the same file. The host logs once which path queries the console
  answers (`Folder paths for LocalState:`), and the game logs the first rebuilt path.
- **Big Nukes "uses too much RAM and crashes".** Nothing in Big Nukes 0.4.1 can use more than a
  few MB for `/bignukes blast 16` (9 chunks, no chunk loading), and build 50's logs hold no
  crashed run: every restart between launcher and game reads "terminated by the system". So the
  host now records evidence: a memory line every time use moves by 64 MiB, its level changes, or a
  minute passes; and `run-state.txt`, so a run that stops while running (a crash, or the system
  ending it) is said at the next start and its output kept as `output-crashed.txt`. A fix waits
  for that log.

## Build 42: the controller reaches the mods in Options > Mods (2026-12-15, passed on the console)

Build 41 passed on the console (Freecam+ toggled with U, the world saved), but in Options > Mods the
D-pad went from the search box straight to Open Mods Folder: the mod rows weren't controller targets,
so no mod could be selected and its Config button stayed off. Build 42 (run 42, same four mods)
registers the rows and the list's scrolling, and the focus selects the mod it lands on.

## Build 41: native mods that change the game's code (2026-12-15, passed on the console)

`xbox/native-gen` applies `[[native.mixin]]`, `[[native.module]]` and `[[native.bridge]]` edits to
`horizon/` on the build machine with horizon-mixins (Horizon's pin, Horizon's patch and
`xbox/native-gen/mixins-sunset.patch`), then checks the game compiles and leaves out the mod each
error comes from. Local trial, all 54 such registry mods, Rust 1.99.1: 28 compile in together,
Freecam+ included; 20 don't fit `0d80655`, 4 don't compile against it, 2 need one of those, 1 has
no 26.3 version. Problems found on the way and fixed: Horizon's `../` module paths and
generated module lists (the tool reads neither), targets spelled for older builds, the tool
dropping `// game-module-…` headers (a module turned private), module files starting with `//!`,
and the build cache keeping one run's edits in the next (`native-edited.txt`).
CI run 41 (manual, `freecam_plus, appleskin_hzn, carryon, bridgingmod`) passed: horizon-mixins
built on the Windows runner, Freecam+'s edit changed `game/interface/perspective.rs`, the check
passed, all four compiled in and shipped in `horizon-native-mods/`.

## Build 34 (2026-12-15, passed): native mods compiled in by CI

A run of xbox-horizon can name registry native mods (input "Native mods to build in", or
`xbox/native-mods.txt`); `xbox/native-gen` fetches and checks them, unpacks their source into
`xbox/native-mods`, and the game's UWP `main` hands their hooks to Horizon's mod host
(`horizon_game::main_with_native`). Their packages ship as `horizon-native-mods/<id>` beside the
exe; the launcher's MODS shows them as BUILT IN. Mods that edit the game's own code are left out.
Guide: [NATIVE-MODS.md](NATIVE-MODS.md). On Linux, appleskin_hzn, centered_crosshair, carryon and
bridgingmod compiled together against `0d80655` (each made for another Horizon commit).
CI run 34 (manual, `appleskin_hzn, carryon, bridgingmod`) compiled all three into the UWP exe
and packed `horizon-native-mods/` beside it. **Passed on the console:** MODS lists the three as
BUILT IN, the game starts with them (content from 5 mods), AppleSkin's hunger overlay and Carry
On's chest pickup work, the world saves and the game returns to the launcher. Seen once, harmless:
`could not open …\game\horizon-mods: Access is denied` in the game (likely the in-game Mods
page opening the folder).

## Build 32 (2026-12-15): what GameInput sees

Console test of build 31 (user, USB mouse plugged in, moved and clicked): no pointer. The log:
`mouse: GameInput version 0 is ready`, then `mouse: first reading from GameInput (buttons 0b0,
wheel 0)` about 2 s in, and nothing after, though the user moved and clicked the mouse. So
GameInput loads and has a mouse reading, but it never changes. The controller still took over.

Build 32 adds a probe to `game_input.rs` (version 0 only), logged as `mouse probe:` lines:
- every device GameInput lists (`RegisterDeviceCallback`, blocking enumeration, any status),
  with its USB vendor/product, HID usage page/id, family and input kinds, and later arrivals;
- the first 6 changes of each reading kind (raw report, keyboard, mouse, controller, gamepad,
  UI navigation), with the device each came from, and the first 32 bytes of a raw report.
That tells whether the mouse is listed, whether its input arrives under another kind (raw HID
reports could be decoded by hand), or whether nothing arrives at all.

Console test of build 32 (2026-12-15, two runs). GameInput lists three devices: the controller
(045e:0b12, family 1), and a mouse (HID 1/2) and a keyboard (HID 1/6) with vendor and product 0000,
family 3 (HID). The mouse and keyboard entries are the USB mouse's: unplugging it took both away
(status 7 -> 0) and plugging it back brought them back, with one fresh mouse reading. A USB
keyboard plugged in later added four keyboard entries, and its keys arrived both through
GameInput (keyboard readings) and the CoreWindow (`virtual key 37`). The mouse's readings never
changed while it was moved and clicked; raw reports came only from the controller. So the
console lists the mouse to this app but withholds its input. Next test: the package's app type
set to App instead of Game in Dev Home (Bandit may run as an App), to see whether the mouse then
reaches the CoreWindow or GameInput.

App type test (user, 2026-12-15): with the package set to App, the game ran (launcher and the
game's title screen), and the mouse still did nothing. **Mouse parked again.** The GameInput
reader stays in (it costs a few log lines and would work if the console ever passes mouse input),
and so does build 32's probe, which logs at most 6 changes of each kind. How Bandit's USB-mouse
build gets the mouse is unknown; its public README doesn't say.

## Build 31 (2026-12-14): the mouse through GameInput

The user reports a USB mouse works in Bandit Launcher on the same console; its README says its
input goes through Microsoft's GameInput API. Builds 4 and 8 got nothing through CoreWindow.
Build 31 (from Microsoft's `GameInput.h` in the public `Microsoft.GameInput` NuGet package only):
- winit's UWP loop loads `GameInput.dll` at run time (`LoadLibraryExW`, which the console allows:
  `check_imports.py` CONFIRMED), creates GameInput, and asks for `IGameInput` version 0 (the
  console's own) or version 1. Each time round it reads the newest mouse reading and queues the
  change: `DeviceEvent::MouseMotion`, a pointer moved within the window while not grabbed,
  buttons and the wheel (`game_input.rs`, `read_mouse`).
- The game draws the controller pointer's sprite at the mouse pointer over menus when the mouse
  has been used, the pointer isn't captured and the controller doesn't have the menu.
- Log lines to look for: `mouse: GameInput version N is ready`, `mouse: first reading`,
  `mouse: first movement or click`, or `mouse: no GameInput (...)`.
Unknown until tested: whether GameInput lists the mouse to this app, the pointer's speed, and the
wheel's units (assumed 120 a notch).

## Build 30 (2026-12-14): Horizon Settings and Mods back on Options

The console's Options screen showed vanilla's greyed Telemetry Data where Horizon has Horizon
Settings and Mods: the build leaves `horizon-extras` out (ground rule 4), and the game hid the two
pages with it. They are local pages, so the port now keeps them (`HORIZON_PAGES`, set unless
`SUNSET_LAUNCHER` is absent); cosmetics, friends, the official server and the rest stay out of the
build. Also found: the shader settings' page strip is fine (that pack had only General), and the
right stick scrolls long menus.

Console test passed (2026-12-14): packs installed from BROWSE, listed and removed on MODS; a new
modless instance (Instance 3) played and restarted into the launcher; Horizon Settings and Mods
open from Options.

## Build 29 (2026-12-14): resource and shader packs from the registry

Console test of build 28 passed: the launcher started first; MVS installed from BROWSE and loaded;
PLAY restarted into Main at Horizon's title with 2 content mods; Quit Game restarted into the
launcher (`The game ended: restarting into the launcher.`, then a launcher run).

Build 29: sub-tabs on MODS and BROWSE; packs (`packs.rs`: `Index::installable`, revocations,
`index::check_file`, plain file names only) into `resourcepacks/` and `shaderpacks/`; REMOVE for
installed packs; the launcher folder's options.txt; a plain message for code found in a mod listed
as content. Checked from Linux against the live registry: one resource pack, one Horizon shader and
one shader pack installed and passed the checks; 27 packs are offered for this game.

## Build 28 (2026-12-14): the launcher runs before the game

Console test of build 27: QUIT closed the app. BROWSE failed: `registry: …\LocalState\game: Access
is denied. (os error 5)`, from `install_lock::normalize_home`, whose `canonicalize` UWP refuses
(Horizon's `prepared_files` already falls back the same way). The 404s for `roles-2.json` are
normal: the refresh looks for a newer key list, as on a PC.

The user's direction: a launcher, not a menu. So the app now has two kinds of run:
- Launcher (no `launch.txt`): game dir `LocalState\launcher`, `SUNSET_LAUNCHER=1`. The page manages
  instances and the selected instance's mods (switches, BROWSE installs) without loading them.
- Game (`launch.txt` names an instance; the host removes it as it starts): game dir is the
  instance, `SUNSET_LAUNCHER=0`, Horizon's own title screen. When `horizon_game::main` returns,
  the host asks `RequestRestartAsync` and keeps handling the window's events for up to 10 s, so
  the app comes back as the launcher. A crash or a system termination also comes back as the
  launcher at the next open, since `launch.txt` is gone.
- `instance.txt` now only remembers the launcher's selected instance.

Unknown until tested: whether the restart after the game's event loop has ended works (it worked
from inside the running game in build 26). If not, the app closes and the next open shows the
launcher.

## Build 27 (2026-12-14): mod downloads on the console, instances, quit

Console test of build 26 (user's logs): the launcher page worked; Day Counter switched on, RESTART
NOW suspended and relaunched the app, and the next start loaded "content from 1 mod(s)". The user
asked for downloads and instances next, and a way to quit.

What build 27 adds:
- `xbox/sunset-launcher/src/registry.rs`: the PC launcher's registry steps, with Horizon's own
  code (`horizon_release_sign::dist_store::refresh` against `horizon_addresses::DIST_BASES`,
  the keys built into Horizon, then the index the verified list pins, checked by size and
  SHA-256 and stored with `index::record::store` in the game folder). Signed lists are kept in
  `LocalState\registry`. Offline, the last verified copy is used. Checked from Linux against
  the live hosts: 374 projects; a content mod (trinketlantern) downloaded and passed
  `index::check_file`.
- BROWSE tab: that sync on a worker, then `mod_registry::listings` (content mods only) and
  `mod_registry::install_current` with the port's downloader (ureq, https only), then
  `mod.<id>:true`. Horizon's own in-game browser reads the same index, so it would now work too.
- `xbox/sunset-launcher/src/instances.rs` and `xbox/uwp-host` (`Folders::game`): instances as
  above (START-HERE). Names: letters, digits, spaces, `-`, `_`, at most 32; the host checks the
  same rule. The output log prints `Game folder (instance): ...`.
- QUIT tab (`Action::Quit`), opaque panels (the sun showed through MODS), the instance's name
  under the logo.

Not done: WebAssembly and native mods from the registry, resource and shader packs, search.
The fps overlay seen over the tabs in build 26's screenshots wasn't looked into.

## Build 26 (2026-12-14): the launcher page and its mod checker

- **What the user saw on build 25:** two mods uploaded to `LocalState\game\horizon-mods\` did
  nothing. Day Counter (`day_counter` 1.0.0, content, `api = "0.2"`) can run: it was never
  switched on. The game loads only mods listed `mod.<id>:true` in `horizon-mods.txt`, and the
  page that switches them (Options > Mods) is behind `horizon-extras`. Freecam+
  (`freecam_plus` 2.0.1) is a **native** mod pinned to Horizon `0a875da`: it never runs from the
  folder, only if built into the package in CI.
- **Found while reading the loader:** when the switched-on mods' rules fail (a missing
  dependency, a wrong version, an incompatible pair), Horizon's loader quits the game at start-up
  (`horizon-mod-host/src/loading.rs`, `mod load refused`). Mods that aren't switched on are
  skipped without a log line.
- **Build 26:** Sunset's launcher page replaces the title menu on Xbox (UPSTREAM-CHANGES.md,
  2026-12-14). The checker is `xbox/sunset-launcher` (unit-tested on Linux, and run against the
  user's two mods: Day Counter "can run", Freecam+ "native, compiled for Horizon 0a875da").
  The log lists every mod it finds with `Sunset launcher:` lines.
- **Not yet:** the background image (the page draws the design with fills, not
  `background.png`), the Silkscreen and Space Grotesk fonts (it uses the game's font), mod icons,
  keyboard arrows on the page (controller and pointer work), the wasm cache `Access is denied`.

## Console test 16 (build 24, 2026-12-14): the console ends a suspended game by its own rule

The suspend test with build 24's logs (to Home only). The user: "it booted to our Sunset logo,
screen went purple, then the Horizon Loading screen, then the menu. we need that Horizon Loading
screen gone."

- The run that was left: `the system is suspending the app: 4914 ms before its deadline; …;
  memory 1668 of 5120 MiB`, `saved inside the system's event; the app took 130 ms`, `the world is
  saved (128 ms)`. No `App memory limit changing` line.
- The start on return: `Activated: kind 0 (0 is a launch); the last run was terminated by the
  system`. The start before it said the same (it followed build 23's test).
- **So:** the console ends a suspended Sunset with its memory well under the limit and the limit
  unchanged. It isn't memory; it is the console's own rule for this app (a sideloaded Dev Mode
  game, most likely). Nothing in the app can keep it alive while suspended, and nothing is lost:
  the world is saved inside the suspend event. **The suspend work is closed**: leaving and
  coming back starts the game again, at the title, with the world as it was left.
- The guide (Xbox button) takes back two of the six cores (`258: 0xa, 259: 0xa, 260: 0xe …`)
  while it is open; they come back with the focus.
- The start on return: loading screen 3948 ms, world renderer 6898 ms (the first start after a
  termination ran a little slower: 3087 and 4656 ms on the one before).

### Build 25: Horizon's boot screen is gone

`ui_theme::draw_boot` (the black screen with "Horizon", "Rust based minecraft client" and the
console's lines, shown until the title's screens exist) fills the window with the splash colour
`#1a0b2e` on UWP instead (ground rule 5: the app isn't called Horizon). The start now goes splash
→ purple → title.

**Passed on the console (2026-12-14):** "no horizon splash any more". Two starts, both to the
title and quit cleanly: loading screen 3139 and 3107 ms, world renderer 4945 and 5781 ms, cores at
1.0 s; `the last run was not running` on both (quit by the user, not ended by the system).

## Console test 15 (build 23, 2026-12-14): suspended properly, then ended at Home

The suspend test, going to Home only. `output-previous.txt` is the run that was left (a world
open); `output.txt` and `latest.log` the start on return. The user: "saw the sunset boot screen
then the horizon boot screen then the game booted", so it started again from scratch.

- **The suspend works.** The run that was left: `Saving and pausing game...`, `window visible:
  false`, `the app entered the background`, `the system is suspending the app: 4997 ms before its
  deadline; told on the window's thread; the loop is in: the loop's wait`, `suspending: saved
  inside the system's event; the app took 319 ms`, `Horizon: suspending: the world is saved (317
  ms)`. Then the log stops, as a suspended process's does. The deadline is 5 s.
- **But the console ended it while suspended:** no `the process was frozen` or `resuming` line
  ever came, and returning started a new process. This time no other game or app was opened.
- **The start on return was suspended too**, at the title (`saved inside the system's event; the
  app took 0 ms`, nothing to save), about 15 s in, after the focus went back and forth (the
  guide), and its log stops the same way.
- **Why it is ended isn't known.** Candidates: memory (an Xbox may lower a suspended app's
  memory limit and end one over it; the game runs with a 5 GiB limit), a Dev Mode rule for
  sideloaded games, or the time away. Build 24 logs what tells them apart.
- Both starts otherwise normal: loading screen 3181 and 3165 ms, world renderer 5972 and 5765 ms.

### Build 24: what changes (diagnostics only)

- The host logs how the system started the app and how the last run ended: `Activated: kind 0
  (0 is a launch); the last run was terminated by the system` (or `closed by the user`, `not
  running`, `suspended`).
- The host logs the app's memory use and limit at the start, and `App memory limit changing: N
  MiB to M MiB; K MiB used` whenever the system changes the limit (a suspended game over its new
  limit is ended).
- The suspend line adds `memory N of M MiB`.

## Console test 14 (build 22, 2026-12-13): the suspend arrives inside the wait

The suspend test again. `output-previous.txt` is the run that was left; `output.txt` and
`latest.log` a fresh start (15:40), played and quit. The user: "it restarted, saw the horizon
boot screen". The app they opened isn't known.

- **Nothing froze this time.** The window turned hidden, no frame waited, and the loop sat in its
  wait. Build 22's new lines say exactly what happened, in order:
  - `CPU sets 21.1 s after the window was activated: … 258: 0xa … 263: 0xa`: the six cores were
    taken back when the guide opened, before the focus went.
  - `window focused: false`, then `Saving and pausing game...` (pausing saves the world).
  - `the system is suspending the app: 4171 ms before its deadline; told on the window's thread;
    the loop is in: the loop's wait (the window's messages)`.
  - `the app entered the background`.
  - `the window hasn't handled its messages for 3 s (its thread is in: the loop's wait …)`.
  - `suspending: the loop didn't get to it in 2671 ms …; the system goes on without the app's
    save`, then nothing.
- **What it means:** the console raises `Suspending` on the window's thread, from inside the
  loop's `ProcessEvents`, and `ProcessEvents` doesn't return while the suspend's deferral is
  outstanding. The loop waited to hand the suspend to the game, and the suspend waited for the
  loop: a deadlock that build 22's fallback broke at 2.7 s. The process was then suspended (the
  log stops there, as a frozen process's does).
- **Then it was ended while suspended**, and returning started it from scratch. Why isn't in the
  log (a suspended process writes nothing). A console keeps one game in memory, so opening another
  game ends the suspended one; opening Home or a small app shouldn't. Build 23's test goes to Home
  only, to tell these apart.
- The deadline: 4.2 s from when the handler ran.
- The fresh start: cores at 1.0 s, loading screen 3210 ms, world renderer 4614 ms, handoff
  1281 ms; 300 frames per 5 s (60 fps) while played.

### Build 23: what changes

- **The save runs inside the system's event.** While the loop waits, it lends the app's
  `Suspended` handler to the `Suspending` callback (a thread-local pointer, set only for the
  wait). A suspend raised there saves at once, takes no deferral, and returns; the system then
  suspends the process inside `ProcessEvents`, and the loop goes on from there on resume. The log
  says `suspending: saved inside the system's event; the app took N ms`. A suspend raised
  anywhere else (inside one of the app's handlers, where calling the app again would re-enter it)
  goes the build 22 way: queued, with the fallback thread.
- **A frozen process is told apart from a stuck loop.** A watch tick that took 4 s or more logs
  `the process was frozen for N s (suspended, most likely)` and starts its counts afresh, so a
  resume doesn't read as a stall.

## Console test 13 (build 21, 2026-12-13): leaving the game ends it

The suspend test: in a world, the Xbox button, another app, then back. Two runs:
`output-previous.txt` and `2026-12-12-7.log` are the run the user left (started 23:32:47);
`output.txt` and `latest.log` a fresh start at 23:34:35, quit from the title. The user sent no
notes on what showed, or on how long they stayed away.

- **The run that was left ends without a suspend.** In order: `window focused: false`, `pointer
  shown as an arrow`, `Saving and pausing game...` (23:34:17; the game pauses half a second after
  it loses the focus, and pausing saves), `pointer hidden`, `the window hasn't handled its
  messages for 3 s`, `the event loop hasn't come round for 6 s`. Then nothing: no `window
  visible: false`, no `suspending:` line, no `resuming`.
- **The game started from scratch 18 s after the pause** (the banner again in `output.txt`), so
  the process was gone by then. Microsoft's documentation says Windows ends an app that does not
  answer its `Suspending` event by the deadline (about 5 s).
- **What it means:** the window's thread stopped inside one of the game's handlers some time
  after the pause, before the message that the window was hidden reached the loop. With that
  thread stuck, the suspend had nobody to answer it. Build 16's first start ended the same way
  ("Console test 9").
- **Most likely where** (not proven: the log could not say which call): the frame. The paused
  game keeps drawing. Once another app covers the window the system shows none of its frames.
  wgpu waits up to 1 s for the swap chain's frame-latency handle, then (wgpu-hal 30.0.1,
  `acquire_texture`) ignores that the wait timed out, draws, and calls `Present`, which waits
  for a display that never takes the frame. `VisibilityChanged` comes too late to be seen.
- **Both starts are otherwise normal.** The run that was left: six cores at 1.0 s, loading screen
  after 2913 ms, world renderer ready after 4637 ms, handoff 1582 ms. The fresh start: cores at
  0.5 s, loading screen 2792 ms, world renderer 4250 ms, handoff 1326 ms.
- **The world was saved** by the pause, 18 s before the new start.

### Build 22: what changes

- **A frame no longer waits inside the swap chain.** wgpu-hal's `acquire_texture` returns
  `Timeout` when the frame-latency wait times out (the game already skips such a frame:
  `NotDrawn::AcquireTimeout`), so `Present` is only called when the system is taking frames.
- **No frames while the window is hidden.** The UWP backend notes `VisibilityChanged` in the
  handler itself (`winit::platform::windows::window_hidden`), and the renderer refuses a hidden
  window's frame as an occluded one (`gfx/uwp_window.rs`). While hidden, the loop asks the
  CoreWindow each round whether it is visible after all, in case the event never comes.
- **A suspend the loop can't reach is let go, not missed.** The `Suspending` handler logs at once
  (`the system is suspending the app: N ms before its deadline; told on …; the loop is in: …`).
  If the loop has not saved and answered 1.5 s before the deadline (3.5 s at most), another
  thread completes the deferral: the system then suspends the process as it stands instead of
  ending it (`suspending: the loop didn't get to it in N ms`).
- **The log says where a stuck loop is.** Both stall lines end with the step the window's thread
  is in (`the app's RedrawRequested handler`, `acquiring the frame's swap chain image`,
  `submitting the frame`, `presenting the frame`, `the loop's wait`, …), and a loop that stays
  away is reported again every 5 s (`still hasn't come round after N s (in: …)`), 12 times at
  most. `the app entered the background` and `is leaving the background` are logged too.
- **Built:** run 22 (commit `0ed6810`) is green; the artifact is `horizon-port-22`. The user was
  asked to repeat the test with it, waiting a full minute before returning.
- **Not known until tried:** whether the frame is where it stuck (the new lines will say),
  whether the DirectX 12 device survives a suspend and resume on the console, and how long the
  console's suspend deadline is.

## Console test 12 (build 21, 2026-12-13): the first start goes through

Two starts (`output-previous.txt` and `2026-12-12-7.log` the first after installing, at 22:41;
`output.txt` and `latest.log` the second, at 22:42). Both reached the title, opened a world and
quit cleanly (`event loop exiting`). Neither logged `Detected unexpected shutdown`. The user sent
no notes.

- **The first start, which ended by itself in build 19, goes through.** Its shader cache was cold
  (`from disk 0`): DXC compiled 98 shaders before the loading screen, 101 by the title and 113 in
  all, 4.2 s of compiling (build 19's first start: 96 in 2.4 s; the compiles now wait for each
  other). Nothing closed or reopened.
- **The window kept answering:** `the window handles its messages every 100 ms while its thread
  builds pipelines`, and no `the window hasn't handled its messages for N s` line on either
  start, so no stretch reached 2 s. The loop itself still stays away while the renderers build
  (`the event loop hasn't come round for 5 s`, then `running again after 5.4 s`, first start
  only); that is expected.
- **The six cores come sooner than ever:** `258: 0xe …` at **1.5 s** on the first start and **1.0
  s** on the second (build 19: 2.3 s; build 17: 7.9 and 9.1 s). The line comes before the tenth
  pipeline on both starts, so the console handed them over well under a second after the early
  frame's window turned visible. In build 19 that took over a second, with the window's thread
  busy; so the handover follows the window handling its messages.
- **First start** (cold): UI bundle ready after 1563 ms, resources loaded in 2.7 s, **loading
  screen shown after 5278 ms** (build 19's first: 5683), terrain pipelines in the background 884
  ms (8 vertex shaders, compiled one at a time with the window thread's), **world renderer ready
  after 8289 ms**, startup handoff 2909 ms (renderer 2744 ms).
- **Second start** (warm: 0 compiles, 112 shaders from disk): UI bundle ready after 1146 ms
  (build 19: 1449), resources loaded in 2.4 s (2.5), first frame at 2.9 s and **loading screen
  shown after 3083 ms** (4085), terrain pipelines in the background 398 ms (404), **world
  renderer ready after 5306 ms** (5983), startup handoff 2145 ms (1762; renderer 1989 ms).
- `Horizon renderer: creating the pipelines` now comes in the same second as the early frame on
  both starts (build 19: 1 to 2 s later, on the log's whole seconds).
- `baked far terrain is out of date; baking it again` came on the first start's world opening
  only, not the second's. Build 19's last session had changed the render distance from 12 to 32,
  so the bake follows a changed setting, not every opening. Closed.
- **Which fix did it is not known:** build 21 changed both the DXC use (a compiler per thread,
  one compile at a time) and the window (answering every 100 ms). The sooner handover of the
  cores points at the window. The user chose to look further only if it happens again; a
  multi-agent look into what restarts the game was stopped unfinished. Leads, if it does, are in
  "Console test 11" below.
- The suspend test followed: "Console test 13" above.

## Console test 11 (build 19, 2026-12-13): DXC works; the first start ended by itself

Two starts a second apart: `output-previous.txt` and its log `2026-12-12-7.log` the first,
`output.txt` and `latest.log` the second (a world played, the render distance set to 32, paused
a few times, quit cleanly: `event loop exiting`). The user sent no notes.

- **DXC works on the console.** `DirectX 12 compiles shaders with DXC (…\dxcompiler.dll) on this
  IntegratedGpu`, and the driver took the shaders the self-built DLL signed. The device now
  offers `SUBGROUP` too.
- **DXIL costs the driver far less than DXBC:** the 8 terrain vertex shaders built in the
  background in **404 ms** from the disk cache (FXC's: 6731 ms in build 16, 7882 ms in build 17).
- **The early frame works:** presented 1 ms after the surface was configured; the window handled
  its messages for 11 and 14 ms and showed (`visible: yes`). On the second start the six cores
  were the game's **at 2.3 s** (`258: 0xe …`; build 17: 7.9 and 9.1 s).
- **Second start** (warm shader cache; 3 shaders compiled): UI bundle ready after 1449 ms (build
  17: 3.7 s), resources loaded in 2.5 s (9.0 s), **loading screen shown after 4085 ms** (6378),
  **world renderer ready after 5983 ms** (14233), startup handoff 1762 ms (2.5 s). 1 to 2 s
  passed between the early frame and `creating the pipelines` (the log's times are whole
  seconds); what the renderer waits for there is not looked into yet.
- **First start** (DXC compiled 96 shaders, 2.4 s in all): loading screen shown after 5683 ms.
  The window's thread built the first renderer from 0.3 to 5.6 s, handling the window's messages
  once, at 1.2 s (the early frame's). Then it built the title's renderer from 5.7 s, while the
  four background threads compiled the 8 terrain vertex shaders with DXC (704 ms). The log stops
  about a second later, at `rebuilt on the same device (55 …)` and `150 pipelines`. There was no
  crash report from the host's exception filter, no panic and no `event loop exiting`. At 2.2 s
  the system had taken 256 and 257 (0xa) but the six stayed 0xa (not the game's), and no later
  change was logged.
- **The user (asked):** the first start "closed itself then immediately reopened BY ITSELF".
  They did not start it again: the console did, a second after the first start's last line.
  Nothing in the client restarts itself here (exit code 75 is a dedicated server's `/restart`;
  `graphics_tuning` needs `horizon-extras`, which this build leaves out, and its
  `exit_if_supervisor_is_gone` acts only in a tuning worker; the GPU search's watchdog covers
  only the device search), and the loop's own ways out (`event_loop.exit()` on an error or a stop
  request) log `event loop exiting`, which is missing.
- **Where it ended, more exactly.** On a healthy start the line after `150 pipelines so far` is
  the world renderer's `Horizon renderer: SraKmd_arden`, in the same second: `finish` (the
  handoff, `loading_screen.rs`) releases the title renderer's surface and atlas and calls
  `build_renderer`. The first start never logged it. The four background threads had logged the
  end of their DXC compiles in that same second, 30 pipelines earlier (109 ms of driver time).
  Other threads keep running for a moment after one thread's fatal error, so the end may have
  begun on one of those four.
- **The console treated that start differently 4 s before it ended:** the cores' flags are polled
  every 500 ms for a minute, so "the six stayed 0xa" covers about eight polls. On the second
  start both changes came in one poll, at 2.3 s, while the window's thread was just as busy
  (no messages handled from 1.2 to 4.0 s). That was before any thread but the window's had
  compiled a shader.
- **Leads if a start ever ends this way again** (none followed up; build 21 has not shown it):
  - Log, in the host, the activation's kind and `PreviousExecutionState` (`CoreApplicationView.
    Activated`, which `Initialize` could subscribe to), and `CoreApplication`'s `Suspending`,
    `Resuming`, `EnteredBackground`, `LeavingBackground` and `Exiting` when their handlers run,
    with the thread and the time since the start. The restarted run would then say how the
    system saw the first one end.
  - Stamp the time into a small file a few times a second and print, at the next start, how long
    the last run lived and whether it ended cleanly.
  - Ask the user whether Device Portal lists a crash dump for the app: a fail-fast (heap damage,
    `abort` in DXC's own C runtime, a stack overflow) leaves one; the system closing the app
    does not. None of those reach `SetUnhandledExceptionFilter`.
  - winit completes the `Suspending` deferral only when the loop next comes round. A suspend
    that arrives while a renderer builds would miss the system's deadline.
- Both starts logged `Detected unexpected shutdown during last game startup` (vanilla's
  `startedCleanly`, set at the handoff). The first start's comes from build 17's second start,
  quit at the title at 10 s, before its handoff (its world renderer took 14 s); the second's from
  the first start.
- **Two causes fit; build 21 removes both** (NEXT-SESSION.md, "Build 21"):
  1. wgpu-hal 30 shared one DXC compiler between threads. DXC's wiki ("Using dxc.exe and
     dxcompiler.dll") says objects made by `DxcCreateInstance` aren't thread-safe and should be
     used on the thread that made them. The first start's only stretch of compiles on several
     threads came just before it ended; the second start compiled 3 shaders, after the
     background threads had finished. Damaged heap memory usually ends a Windows process at
     once, without the exception filter, which fits the missing crash report.
  2. The window had shown (the early frame) and then went 4.4 s without handling its messages
     while the renderers built. The system may close a window that stops answering. Earlier
     builds kept the splash screen up through that stretch.
- Build 21 passed ("Console test 12" above). The suspend test failed ("Console test 13").

## Console test 10 (build 17, 2026-12-13): the cores come with the window

Two starts (`output-previous.txt` the first after installing, with a world played and quit;
`output.txt` the second, quit at the title at 10 s) and the first one's log. Compared with build
16's second start (its `2026-12-12-6.log`, uploaded again).

- **The six cores are the game's once its window shows.** At start: `256: 0x0, 257: 0x0, 258:
  0xa … 263: 0xa`. Then `CPU sets 7.9 s after the window was activated: 256: 0xa, 257: 0xa, 258:
  0xe … 263: 0xe` (9.1 s on the second start). From then the six are flagged "allocated to this
  process" and the system holds 256 and 257. Before then the game ran on 256 and 257, shared with
  the system, while the six stood idle. The change came 1.5 and 2.6 s after the first frame (6.4
  and 6.5 s), and after the event loop came round again (it was busy for the first 6.5 to 7.2 s).
  The host's count of 6 for the pools is right.
- **So the start got slower:** five loader workers and the six-thread pools shared those two cores
  with the main thread. UI bundle ready after 3.7 s (build 16: 1.4 s); **loading screen shown
  after 6378 and 6485 ms** (4024), with about 3 s between `pipelines ready` and the first frame
  (none in build 16); resources loaded in 9.0 and 10.2 s (7.9 s with one worker); terrain
  pipelines in the background 7882 ms (6731); world renderer ready after 14233 ms (12933); handoff
  2.5 s (2.9 s). The user saw about 7 s to the loading screen.
- **Controller on the title works:** `first of the controller buttons as keys at 8.3 s: virtual
  key 212, pressed (passed on as ArrowDown)`; after the handoff they go to gilrs (`not passed on:
  the game reads controllers through Windows.Gaming.Input`). The user: "controller seemed to
  work". No double presses reported.
- **Build 16's first start's end** (asked): the user switched to another app; it was not a freeze.
  No suspend lines were logged then; whether the console suspended the game is still open.
- Each world opening logged `baked far terrain is out of date; baking it again`. Not looked into
  yet.
- **Build 19** presents a frame as soon as the surface is configured and lets the window handle
  its messages (NEXT-SESSION.md, "Build 19"), so the cores should come seconds sooner.

## Console test 9 (build 16, 2026-12-13): the loading screen at 4 s

Two starts (`output-previous.txt` the first after installing, `output.txt` the second) and the
first one's `latest.log`.

- **Loading screen shown after 4435 and 4024 ms** (build 15: 23.3 s). The loading renderer left
  out its terrain pipelines (`the loading screen leaves its terrain pipelines out; 8 vertex
  shaders are built in the background`), and the title artwork followed at once.
- **Terrain pipelines built in the background: 8 vertex shaders in 15053 and 6731 ms.** The first
  start loaded its core tables at the same time (15.5 s, against 6.2 s on the second). On the
  second start the first four, started together, took 3.8 to 4.2 s each (one alone takes 2 to
  2.6 s); the last four took 1.9 to 2.5 s each, after the window had turned visible (about 5 s).
- **World renderer ready after 20812 and 12933 ms** (build 15: 24.6 to 26.1 s); startup handoff
  2.3 and 2.9 s (renderer 2.1 and 2.7 s). Its 70 pipelines cost the driver about 130 ms: no
  `driver for Terrain … took` line after the background build, and no `waited N ms` line.
- **Cores, wrong:** `CPU sets …: 256: 0x0, 257: 0x0, 258: 0xa, … 263: 0xa`. 0xa is "allocated"
  (2) and "real time" (8), not "allocated to this process" (4). The host read the six as another
  process's and gave the pools 2 (`Processors: 8 visible, 2 for the game's thread pools`;
  `1 worker threads`). Resources still loaded in 17.2 s and 7.9 s (build 15, with 8: 25.0, 10.5
  and 7.3 s). Phase 0's spike, which drew at once, found the same six marked as its own; the
  speed of the first four shaders against the last four suggests the console hands a Game its
  cores only once its window is visible. Build 17 counts the six as the game's on an Xbox and
  logs when the flags change.
- **Controller on the title:** the presses at 6.0 s and 14.2 s (virtual key 212, the left stick
  down) arrived as keys and were dropped; the controller worked only from the handoff. Build 17
  passes them to the startup menu.
- **First start's end:** 4 s after a world opened the window lost focus (`Saving and pausing
  game...`), then `the event loop hasn't come round for 5 s`, and the log ends, with no suspend
  lines. Asked the user what happened there. The second start closed cleanly from the title.
- Unchanged warnings: the wasm cache's `Access is denied`, the narrator's `Class not registered`,
  and wgpu's note that `vs_stars` writes its position without `@invariant` (upstream).

## DXC without Microsoft's indemnity (2026-12-13)

Horizon compiles DirectX 12 shaders with DXC on integrated GPUs (the console reports one) when
`dxcompiler.dll` is beside the game; its Windows zip ships Microsoft's release v1.9.2609
(`tools/ci/fetch_dxc.py`). That DLL imports only kernel32, ole32, oleaut32 and advapi32, and DXIL
might cost the console's driver less than FXC's DXBC (Horizon measured about 50 % faster
compiles on an Intel laptop GPU). The user asked for a way that holds nobody liable.

- **Microsoft's binaries** (`LICENSE-MS.txt` of the release zip): use "solely for use on
  Windows"; a distributor must make end users agree to terms that protect the code and Microsoft
  at least as much, and must "indemnify, defend, and hold harmless Microsoft from any claims …
  related to the distribution or use of your applications", except claims based solely on the
  unmodified DLL. The Windows SDK's list of distributable files names classic Windows apps.
- **The source** (github.com/microsoft/DirectXShaderCompiler, `LICENSE.TXT`) is under the
  University of Illinois/NCSA licence: keep the copyright notice and disclaimer with the
  binaries. No indemnity, no limit on the kind of app.
- **Signing is in the source:** since DXC 1.8.2505 the compiler always validates with its
  internal validator, and the source holds the retail hash the D3D12 runtime checks
  (`lib/DxilHash/DxilHash.cpp`, `ComputeHashRetail`, used by `HashAndUpdate` in
  `tools/clang/tools/dxcvalidator/dxcvalidator.cpp`, NCSA, checked 2026-12-13). So a
  `dxcompiler.dll` that CI builds from the source signs shaders as Microsoft's does, without
  Microsoft's terms.
- **Not known until tried:** whether the console's D3D12 takes those shaders (the same hash, so it
  should), the build's time on a 4-core runner (an LLVM-sized build: cache it by tag), linking the
  C runtime statically so it imports nothing outside the console's list (check with
  `check_imports.py`), and whether DXIL is faster on this driver at all.
- **Off switch:** `WGPU_DX12_COMPILER=fxc` in `environment.txt` (Horizon's `with_env`).
- **Built (user's go-ahead, 2026-12-13):** `xbox-dxc.yml` runs `xbox/tools/build_dxc.ps1`:
  tag v1.9.2609 (commit 01b62ad), CMake with `PredefinedParams.cmake` and Ninja, Release,
  static C runtime, SPIR-V, DXIL conversion and tests off. Run 1 took 27 minutes on
  `windows-latest`. The DLL is 17.6 MB. Its probe shader came out signed (DXBC header, a
  non-zero hash). It has 141 imports from kernel32, ole32, oleaut32 (by ordinal) and advapi32
  (ETW), all on the console's list, with no desktop C runtime and nothing delay-loaded. The
  cache keeps the DLL by tag and script hash.
- **Build 18 packs it:** the `dxc` job of `xbox-horizon.yml` (from the cache; it fails if an
  import is missing: `check_imports.py --dll --strict`). `package.ps1 -Extra` puts
  `dxcompiler.dll`, `DXC-LICENSE.txt`, `DXC-ThirdPartyNotices.txt` and `DXC-NOTICE.txt` (tag,
  commit, SHA-256, off switch) beside `horizon-client.exe`; the README credits it. No change to
  Horizon's code: the console reports an integrated GPU, so `open_backend` asks for a DXC
  instance with the bundled DLL. The DLL is not a game file, so ground rule 2 doesn't cover it.
- **On the console (build 19, "Console test 11"):** the driver takes its shaders, and builds the
  terrain vertex shaders from DXIL in a fraction of the time. wgpu-hal shared one compiler
  between threads, against DXC's own rule; build 21 gives each thread its own, and on UWP lets
  one compile run at a time.

## The Xbox Store (the user's goal, 2026-12-13)

The user would like to publish Sunset on the Xbox Store for free one day. Found on 2026-12-13
(not legal advice):

1. **UWP games aren't accepted in the Xbox Store** any more (Microsoft's Xbox UWP FAQ, updated
   2026-01-14; see HANDOFF.md). Console games go through ID@Xbox: approval of the game concept,
   then the GDK with Xbox extensions, which only licensed partners get. The UWP host would be
   replaced by a GDK one; Dev Mode stays the way to run this build.
2. **Minecraft is Microsoft's.** Store policy 11.2 (Store Policies 7.20, effective 2026-10-22):
   content must be "originally created by the application provider, appropriately licensed from
   the third-party rights holder, used as permitted by the rights holder, or used as otherwise
   permitted by law". The Minecraft EULA: don't distribute or make commercial use of anything
   Mojang made without permission, and tools must not seem official. A Store version needs
   written permission from Mojang/Microsoft first; being free doesn't change that.
3. **Every Store publisher takes on liability.** The App Developer Agreement (version 8.11,
   effective 2026-04-17), "Duty to defend": the publisher defends and indemnifies Microsoft
   against third-party claims that the app infringes someone's rights, about its use or
   failure, product liability, and more. That can't be avoided, only made small: permission from
   the rights holders, and a company rather than a person as the publisher.
4. **Licences:** the agreement lets a publisher give customers its own licence terms (no more
   restrictive than Microsoft's usage rules) and leaves open-source compliance, source code
   included, to the publisher. Whether Horizon's LGPL-3.0 fits a console store needs someone
   qualified.

## Console test 8 (build 15, 2026-12-12): building the terrain pipelines at once barely helps

Three starts: two game logs (`latest.log` rotated as `2026-12-12-6` and `-7`, local times 17:12
and 17:14) and the third start's `output.txt`. (`2026-12-12-5`, 12:09, is console test 7's crash.)

- **Loading screen at 24.0, 23.3 and 23.3 s** (build 10: 26.0 and 26.6 s); world renderer ready
  at 26.1, 24.6 and 25.8 s. The event loop stood still for 23.4 s.
- **The driver builds terrain pipelines about one at a time.** The flat set's 7, started at
  once, took 3.5 to 9.9 s each and were all done at 9.9 s; the pulled set's 5 took 2.9 to 6.9 s.
  Counting every vertex shader compiled, the driver got through them about 1.4 times as fast
  as one after another, but 3 and 2 of them only repeated another pipeline's shader, which one
  after another costs milliseconds: the sets took about 8 and 6 s that way (build 10).
- **What costs is the vertex shader, and the driver keeps it.** Pipelines sharing a vertex
  shader (`Terrain solid`, its `(flipped)` and `(mirrored)` copies, and the HDR variants) took
  milliseconds when built after the first; started at once, each compiled it again. The two
  renderers after the first frame (title artwork, world) made ~140 more pipelines, terrain ones
  included, with other formats and constants, in about 130 ms of driver time in all: the driver
  keeps compiled vertex shaders for the process. Eight terrain vertex shaders (`vs_terrain`,
  `vs_terrain_flat`, `vs_section_flat`, `_opaque`, `_cutout`, `vs_section`, `_opaque`,
  `_cutout`) at ~2 to 2.6 s each are about 19 of the 23 s, and the loading screen's renderer,
  which draws no terrain, paid for all of them.
- Resources loaded in 25.0, 10.5 and 7.3 s. The first start (right after the install) read its
  core tables in 22.9 s instead of 4 to 5: the 12 pipeline threads may have starved it.
- **Played:** a world opened twice in the first start and once in the second, about a minute in
  all; no errors in the logs. Both game logs end at "Saving and pausing game..." with no
  shutdown lines, and `output.txt` ends with "event loop exiting".
- **The suspend save was not reached:** no `suspending` line in any log.
- Display 3840x2160 at 59.94 Hz, "already at the fastest rate" (as in console test 7).
- **Build 16** (`gfx/terrain_warm.rs`): the loading screen's renderer gives each terrain
  pipeline a stand-in that draws nothing, and builds one pipeline per terrain vertex shader on 4
  threads in the background; the title shows meanwhile, and the handoff to the game waits until
  they are built, so the world renderer's come from the driver's cache. Building at once
  (`par::PIPELINES_AT_ONCE`) is off again. `environment.txt` in LocalState with the line
  `HORIZON_TERRAIN_LATER=0` turns the background build off.

## Console test 7 (run 12 = builds 12 and 13, 2026-12-12): the pipeline blob removes the device

Two starts, both crashed at once: "No graphics driver … (DirectX 12 device: Parent device is
lost)".

- The driver reports shader cache support flags `0x63`: a pipeline's blob (1), pipeline
  libraries (2), and the shader cache session controls (0x20, 0x40); no automatic cache (4, 8).
- The first pipeline (wgpu's indirect-validation compute pipeline) was built normally in 17 ms;
  the `GetCachedBlob` that followed returned `DXGI_ERROR_DEVICE_REMOVED`, and every call after it
  failed ("Placed buffer creation failed", `DeviceError(Lost)`). Builds before 12 make the same
  pipeline without asking for its blob and run, so the blob is the cause. The cache is off again
  (`pso_cache::ENABLED = false`) from run 13. `ID3D12PipelineLibrary` would go through the same
  driver path: untested, and a failure crashes the game.
- **Display:** the console outputs 3840x2160 at 59.94 Hz, 36 bits (the window is still
  1920x1080). Offered modes: 3840x2160 at 59.94, 50 and 23.976 Hz; 1920x1080 at 50 and
  23.976 Hz; 1280x720 at 50 Hz. "Already at the fastest rate": build 11's request works as meant
  on a 60 Hz display.
- The suspend save was not reached.

## Console test 6 (build 10, 2026-12-12): where the start-up time goes

Two starts, both `output.txt` files, plus `latest.log`:

- **The shader cache works:** "151 shaders read" on both starts; FXC compiled nothing (0 ms).
- **The driver is the cost:** `CreatePipelineState` took 24.1 s and 25.2 s in all, for 120
  pipelines before the first frame. About 11 of them take ~2 s each: "Terrain solid", "Terrain
  solid opaque", "Terrain solid cutout", their "(flat)" variants, "Terrain translucent (flat)",
  and the first three again. The other ~110 take ~1.5 s together. The renderer's two rebuilds
  after the first frame keep their pipelines (another ~140, 1 s in all).
- Loading screen at 26.0 / 26.6 s, world renderer ready at 27.9 / 28.5 s. Resources loaded in
  6.4–8.6 s alongside.
- Render distance 25 → 32 in a world: no crash. Surface Mailbox (VSync off), "6 frames ahead".
- Build 12 keeps what the driver built (`third_party/wgpu-hal/src/dx12/pso_cache.rs`).

## Highest refresh rate (user decision, 2026-12-12)

The port is meant for other players too, so it should run at the fastest refresh rate the
console offers, though the user's own display is 60 Hz. From build 11 the window backend asks the
console for the supported HDMI mode with the highest refresh rate at the current resolution
(`third_party/winit/src/platform_impl/uwp/display_mode.rs`): 120 Hz on a display and console that
allow it, nothing changes on a 60 Hz one. It asks again when the window shows after being in the
background, and logs every mode offered. It keeps the resolution, so the window's size and scale
stay; faster modes at other resolutions are only logged (a player can set the console to that
resolution). A player needs "Allow 120 Hz" on in the console's video modes.

## Name and look: Sunset (user decision, 2026-12-12)

The app shows as **Sunset**, with synthwave images drawn by `xbox/tools/make_assets.py` (the
triangle kept, now a striped sunset over a neon grid; background `#1a0b2e`). The description and
the first line of `output.txt` still say it is an unofficial port of Horizon. The package identity
(`UnofficialHorizonXboxPort.Game`, publisher `CN=UnofficialHorizonXboxPort`) and the artifact's
`HorizonPort` file name stay, so each build still installs over the old one and keeps LocalState
(the game files). Renaming the identity would need the game files uploaded again.

## Console test 5 (build 7, 2026-12-12): sound works, over 140 fps

- **Sound works** (the user's words: "sounds worked fine"). Phase 4 is done.
- **Over 140 fps** with VSync off, render distance 30 and LOD distance about 40,000 chunks
  (Horizon's distant-terrain setting), in a world, no crash. The display still shows 60 frames a
  second (the F3 line ends `@60Hz`). The user's display is a 60 Hz monitor (FreeSync, 48–72 Hz),
  so a 120 Hz output mode is not possible there: the extra frames only lower input lag.

## Phase 3 console test 4 (build 7 again, 2026-12-12): out of memory at render distance 80

- **Present Mode Immediate changed nothing:** the frame rate stayed at 60. Horizon only applies
  Present Mode when VSync is off; with VSync on the surface is always Fifo (vanilla's rule).
- **Crash:** render distance raised from 32 to 80 (the user set 82), fps fell to about 44 while
  flying, then `memory allocation of 524288 bytes failed`: the 5 GiB a game gets on the console
  ran out. Render distance 32 played fine. Build 9 caps render distance at 32 (vanilla's limit)
  on UWP builds (build 8 had the same cap; build 9 replaced it before it was tested); a saved value above it reads as the default (12), so the next start is safe.
- **Mouse: still nothing.** Build 4 showed no pointer events even with the arrow cursor set, so
  a null cursor isn't the cause. Microsoft's answer is that a UWP app can't turn on hardware mouse
  support itself; the publisher has to have it enabled for the title. Parked for good: keyboard
  and controller work.

## Phase 3 console test 3 (build 7, 2026-12-12): passed

- **No crash.** The audio thread runs; music and sounds were decoded all session
  (`symphonia` streams), and the game exited cleanly ("event loop exiting").
- **Played:** several worlds created and loaded, an Amplified one among them, about 14 minutes.
  The user: never below 60 fps, no spikes. The log shows 300 frames per 5 s: the surface is Fifo
  (VSync on, vanilla's default), so the frame rate is held at the TV's 60 Hz.
- **Start-up:** resources in 7.8 s, first frame (the game's loading screen) at 25.7 s, nearly all
  of it FXC building pipelines.
- **Changing video settings stalls the game for 21–27 s:** each HDR switch rebuilt the renderer
  ("made again … in 26563 ms", then 20996 ms), recompiling the pipelines with FXC while the
  event loop waited. HDR went on, then off 3 s later ("the display stopped reporting HDR").
  Same cause as the start-up time: DXC beside the exe and/or a pipeline cache.
- Harmless: "shader pack : The system cannot find the file specified" (the shader pack screen,
  with no packs), gilrs "No mapping found for UUID 0000…" (default mapping works).

## Phase 3 console test 2 (build 6, 2026-12-12)

- **Path fallback confirmed:** both starts logged "canonical path refused (Access is denied)",
  and the first wrote `horizon-data.bin` (16 s); the second found it and skipped the write.
  Whether the text is now readable wasn't reported (logs only); build 7's test asks.
- **Both starts crashed** about 32 s in, as sound started: `exception 0xc0000008` (STATUS_INVALID_HANDLE)
  on thread `cpal_wasapi_out`, at the same address in both runs, inside a system DLL (the exe
  "offset" printed was meaningless there). cpal 0.16.0 raises the audio thread's priority with
  `SetThreadPriority(HANDLE(thread id))`: an id passed as a handle. A PC only fails the call; the
  console checks handles strictly and raises the exception. Build 7 vendors cpal 0.16.0 in
  `horizon/third_party/cpal` with cpal 0.17's fix (`GetCurrentThread()`), and the crash report
  now names the module holding the address and the offset into it.
- Start-up timing: resources in 15–17 s and first frame at about 30 s, both slower than build 5
  (5.6 s, 20–24 s); probably because build 5's folder walk found almost nothing to load. Not
  measured.

## Phase 3 console test 1 (build 5, 2026-12-12)

- **Game files:** Device Portal's file explorer unpacks an uploaded `.zip` by itself, into a
  folder named after it, so the host's unpacker never sees a zip. The tester renamed the
  unpacked `26.3` folder to `resources` instead (the test steps now say so). After build 15
  the unpacker is gone: the host uses whichever one LocalState folder holds the manifest.
- **Loads:** resources in 5.6 s (35,723 block states, 1,658 items, 67 biomes); 7 worker
  threads; the title screen's first-start screens with the panorama, at 60 fps (Fifo). The
  controller connects. Audio finds "Digital Output (Virtual Audio Device)". The narrator fails
  ("Class not registered"), which only turns narration off.
- **All text was missing-glyph boxes,** with no font error logged; the font files were all
  there. The likely cause: `fs::canonicalize` fails on the console. Horizon's folder walk
  (`resource_source::walk`) skips a folder whose canonical path it can't get, without a word,
  so no font was found (nor anything else found by listing a folder, such as atlas textures and
  models). The same call is the first step of writing `horizon-data.bin`, which failed with
  "Access is denied". Build 6 falls back to the absolute path on UWP when it fails (not for a
  missing path), and logs "canonical path refused" once if it happens. The same fallback went
  into the Windows paths of world saving (`durable::replace`, the region store's rename, the
  world-folder check).
- **2 of 3 starts crashed** right after the window turned visible, with no message. On UWP
  Rust doesn't report a stack overflow, and nothing reported native faults, so build 6's host
  prints the exception code, address, offset into the exe and thread name. Offsets map to code
  with `horizon_client.pdb` (kept in the build's `build-info`).
- `wasm module cache disabled … Access is denied` in `game\.horizon-cache`: harmless (only
  wasm mods use it).

## Phase 2 console test 2 (build 4, 2026-12-12)

- **Controller works through gilrs** (Windows.Gaming.Input): "Controller connected: Xbox One
  Game Controller" about a second after the first frame; A closed the screen. The CoreWindow also
  reports its buttons as keys (virtual keys 195 to 218), which the backend only logs.
- **Keyboard works:** Esc arrives as virtual key 27, scan code 0x1, and closes the screen.
- **Mouse: nothing arrives.** The tester moved and clicked a USB mouse; the log has no pointer
  events and no `MouseDevice.MouseMoved` motion, though setting the arrow cursor succeeded. So
  it's not only that no pointer is drawn: the console doesn't pass the mouse to this app.
  Parked; controllers come first.
- **Slow first frame: 24 s,** nearly all of it in "creating the pipelines" (the watchdog logged
  the loop stalled there). FXC compiles every HLSL shader at start. The full game has many more
  pipelines, so phase 3 needs DXC (Horizon uses it on integrated GPUs when `dxcompiler.dll` is
  beside the exe, and the Series X reports `IntegratedGpu`), a shader cache, or both.
- **Cores:** memory limit 5.00 GiB (so it runs as a Game), yet still no CPU set "allocated to
  this process", even checked after the window came up and retried for a second. The window only
  turned visible after the first frame, 24 s in; phase 0's spike drew within a fraction of a
  second, which may be the difference. Pools are sized to all 8 processors for now.
- GPU name `SraKmd_arden`: Arden is the Series X GPU.

## Phase 2 console test 1 (build 2, 2026-12-12)

- The game starts, finds its LocalState folders, and shows the "files missing" screen.
- Graphics: `SraKmd_arden` (DirectX 12, reported as an integrated GPU), FXC shaders, a
  1920x1080 `Bgra8Unorm` swap chain in Mailbox mode, **HDR10 (PQ) output**. First frame
  presented.
- Controller, keyboard and mouse showed no reaction. That screen is Horizon's desktop page: it
  ignores controllers, quits on Esc, and only has a Quit button for the mouse. The log had no
  input lines, so it can't tell "input never arrived" from "the loop stopped after the first
  frame". Build 3 logs both (winit `diagnostics.rs`).
- Retried: **Esc on a USB keyboard closes the screen.** So keyboard input reaches the game
  through the CoreWindow, and the event loop keeps running after the first frame. Still
  unknown: the mouse (no pointer was visible) and controllers through gilrs.
- No CPU set was allocated to the process (phase 0 had six), though it was set to Game. The host
  looked before `CoreApplication::Run`; phase 0 looked inside `IFrameworkView::Run`. Build 3
  looks once the window is up (retrying for up to a second), then sets `HORIZON_WORKER_THREADS`
  and prints the cores and the memory limit.
- `wasm module cache disabled: ...\game\.horizon-cache/wasm: Access is denied`. Harmless for
  now (only wasm mods use it); to look into in phase 3.

## Phase 2 design (2026-12-12)

- **winit gets a UWP backend instead of Horizon getting a `HostWindow` layer.** The handoff
  planned to put Horizon's window behind a new trait, which touches about 22 files and every
  upstream update after. Instead, winit 0.30.13 is vendored in `horizon/third_party/winit` with a
  new backend (`src/platform_impl/uwp/`), patched in through `[patch.crates-io]`. Horizon's own
  code keeps using winit unchanged, so upstream updates stay simple. The backend:
  - runs the event loop on the CoreWindow's thread, pumping `CoreDispatcher::ProcessEvents`
    (`Poll`, `Wait` and `WaitUntil`, the last with 1 ms high-resolution sleeps);
  - gives one window, the CoreWindow, whose `ICoreWindow` pointer goes to wgpu as a WinRT
    window handle (`CreateSwapChainForCoreWindow`, from the phase 0 hal patch);
  - maps keys by scan code (set 1, extended keys as `0xE0xx`), with text from
    `CharacterReceived`, system keys (Alt, F10) from `AcceleratorKeyActivated`, and gamepad and
    remote navigation keys left out, since the game reads the controller through
    Windows.Gaming.Input;
  - maps the mouse: pointer position, buttons, wheel, and raw motion from
    `MouseDevice::MouseMoved`. A hidden or grabbed cursor is a null `PointerCursor`, UWP's
    relative-mouse mode;
  - sends focus, visibility, size, and suspend/resume (`Event::Suspended` holds the suspend
    deferral until the app's handler returns);
  - marks `BackRequested` handled, so the controller's B button doesn't send the game to the
    dashboard.
- **The UWP host is new port code in `xbox/uwp-host`.** It runs `CoreApplication::Run` with one
  view and calls the game from `IFrameworkView::Run`, on the CoreWindow's thread, which has the
  full 136 MiB stack. It sends standard output and error to `LocalState\output.txt`, and points
  `APPDATA`, `LOCALAPPDATA`, `HOME`, `USERPROFILE`, `HORIZON_HOME`, `TEMP` and `TMP` into the
  app's folders. The game gets `--game-dir`, `--home` and `--resources` in LocalState through a
  new `set_arguments`, because a UWP app's command line holds only `-ServerName:`.
- **Package** `UnofficialHorizonXboxPort.Game`, display name "Horizon port (unofficial)",
  version `0.2.<run>.0`, with the same plain images as the spike.
- **Shaders compile with FXC** (`d3dcompiler_47.dll`, which phase 0 found on the console). Horizon
  would use DXC on an integrated GPU like the Xbox's, but its DLL isn't there, so it falls back to
  FXC by design. DXC was about 50 % faster on an Intel laptop GPU, so a DXC that loads under UWP
  is a phase 3 performance item.
- **Thread pools get the 6 cores the game is given.** The host sets `HORIZON_WORKER_THREADS`
  (Horizon's own override), since `available_parallelism` says 8. No game build has found a CPU
  set marked as the process's; build 16 found the game's six marked "allocated, real time"
  instead, so from build 17 the host counts those on an Xbox (6), else 6 when none is marked
  (device family `Windows.Xbox`), and logs when the flags change in the first minute.
- **Still to do for a playable build (phase 3):** save the world when the console suspends the
  game (build 13 adds a `suspended` handler: `Game::save_for_suspend`; to test on the console); check that Horizon's server-thread core pinning
  (`horizon-threads/src/server_core.rs`) picks one of the game's cores; get the prepared game
  files onto the console.

## Build machine facts (GitHub `windows-latest`, checked 2026-12-11)

- Windows Server 2025, Visual Studio 2026 18.12 (MSVC 14.52.37025), Windows SDK 10.0.26100.
- MakeAppx, SignTool, MakePri, and the App Certification Kit's `SupportedAPIs-x64.xml` are present.
  So is the UWP VCLibs package. `delayimp.lib` exists only in the desktop lib folder.
- **2 vCPUs and 8 GB RAM**, because the repo is private. Disk free: about 27 GB on C:, about 110 GB on D:.
  A full Horizon build will be slow on this. On a private repo, Windows runners also use up the
  monthly free Actions minutes faster than Linux ones. Making the repo public would give 4 vCPUs and
  no minute limit. The repo holds no Minecraft files, so making it public would be safe.

## Phase 0 build (CI run 3, commit `b0a7910`)

- `xbox-spike.exe` is 5 MB, linked with `/APPCONTAINER`, Windows GUI subsystem, 136 MiB stack reserve.
- It links the store CRT (`vcruntime140_app.dll`) and the OS's UCRT. The package depends on
  `Microsoft.VCLibs.140.00` 14.0.33519.0 or later, and the artifact includes that package.
- Import audit: 25 DLLs loaded at start-up, every function on the supported-API list except ntdll's
  native API. dxgi, oleaut32, user32 and ws2_32 are delay-loaded. The user32 functions outside the
  list (`QueryDisplayConfig` and friends, `GetClientRect`) are only reached through wgpu-hal's
  Win32 window path, never through the CoreWindow surface.
- Signed with a self-signed `CN=UnofficialHorizonXboxPort` certificate. A new one is made on each run,
  unless the `XBOX_SIGNING_PFX_*` secrets are set.
- Run 1 failed because PowerShell split `-Zbuild-std=std,panic_unwind` at the comma. Run 2 built,
  but the audit found start-up imports of setupapi and `GetActiveProcessorCount`. Run 3 removed both.

## Phase 0 results (Xbox Series X)

Report: [reports/phase0-series-x-run3.txt](reports/phase0-series-x-run3.txt) (spike build 3,
console OS 10.0.26100.9662, SKU `XBOX_SCARLETT_AN`). The user saw the colours change, and the
triangle moved with the stick and turned white with A. The beep wasn't heard because the headset
was off, but the report says XAudio2 played it.

| Question (HANDOFF.md section 6) | Answer | What it means for the port |
|---|---|---|
| Desktop DLLs | user32, gdi32, comctl32, advapi32, shell32, ole32, psapi, iphlpapi, userenv, hid, setupapi, winhttp, dbghelp, xinput1_4, d3dcompiler_47 and xaudio2_9 all load. **opengl32, dxcompiler and the desktop vcruntime140 do not.** | Static imports of those DLLs won't stop the exe loading. The CI audit can allow the functions the spike found. GL must be compiled out. DXC isn't on the console: use FXC, or bundle a DXC that works on UWP. |
| D3D12 capabilities | `SraKmd_arden`, UMA, reports FL 11_0, **resource binding tier 3**, heap tier 2, **shader model 6.4**, 64-lane wave ops. No mesh shaders, ray tracing or enhanced barriers. | wgpu's Tier 1 filter doesn't apply. wgpu picks the GPU (Microsoft Basic Render is the second adapter). |
| `std::env::args()` | `[exe path, "-ServerName:App.AppX….mca"]` | As expected: pass the game an explicit argument list. |
| Stack | The `Run` thread has the full 136 MiB reserve. Threads of 136 MiB and 512 MiB start. | No extra game thread needed for the stack. |
| Cores | 8 logical processors visible (`available_parallelism` = 8), but only **6 are allotted to the game** (CPU sets 258–263; core 0's pair belongs to the system). | Size thread pools to 6, not 8. |
| Memory | Game type: **5.00 GiB** limit. Committed 4.75 GiB more before it failed. The GPU's local budget is about 4.1 GiB of the same memory. | Everything, GPU memory included, fits in 5 GiB. |
| Display | CoreWindow 1920×1080. HDMI 1080p at 59.94 Hz; the TV only offered modes up to 1080p60. Present modes **Mailbox, Fifo, Immediate**. Formats include Rgb10a2 and Rgba16Float. | Uncapped frame rates (Immediate or Mailbox) are possible. 4K and 120 Hz output still need testing. |
| JIT memory | RW→RX works with and without the `*FromApp` calls, and so does RWX (`codeGeneration`). | Cranelift may work for wasm mods (faster than Pulley). Phase 3 can try it. |
| Files | Rust's std refuses hard links on UWP ("not supported"). Symlinks fail (privilege). Rename-over works. LocalState has 27 GiB free of 30 GiB. The package folder was writable, but don't rely on it. | Use copies, not links. |
| Network | LAN multicast (224.0.2.60:4445), TCP listen on 25565, **mio's AFD polling**, DNS and outbound TCP all work. | Open to LAN and servers should work. |
| Audio | **`MMDeviceEnumerator` works** (default endpoint found). XAudio2 works. | cpal's WASAPI path may already work, which would make phase 4 small. |
| Controllers | No gamepad at start-up; it appears about 1 s later. Stick and A arrive through Windows.Gaming.Input. | gilrs on WGI should work, as long as it copes with the late arrival. |
| C runtime | `vcruntime140_app.dll` loads from the VCLibs package, and the desktop `vcruntime140.dll` is absent. Device Portal accepted the self-signed package. | Keep the store CRT and ship VCLibs with each build. |
| wgpu | The CoreWindow surface works. 60.0 fps with Fifo, worst frame 17.1 ms over 60 s, no surface errors. 263 MiB in use after set-up. | The hal patch is ready for Horizon. |

Still unanswered: Xbox One and Series S (run the same spike there when one is available),
`CreateHardLinkW` called directly, Device Portal's zip upload with `extract=true`, any LocalState
size cap, and 4K or 120 Hz swap chains.
