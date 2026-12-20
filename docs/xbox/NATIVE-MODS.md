# Native mods on the console

The console can't compile Rust, and a UWP app can't load a mod library. So Sunset builds the
native mods you choose **into the app** when GitHub builds it. Each new list needs a new build
and a new install. Content mods, code (WebAssembly) mods, resource packs and shader packs don't
need any of this: the launcher's BROWSE tab installs them on the console (code mods from its
MODS sub-tab, after a question). Native mods have their own **NATIVE** sub-tab in BROWSE.

## From your phone

1. Pick the mods on Horizon's site, `https://playhorizon.dev/mods`. A mod's id is the last part
   of its page's address: `https://playhorizon.dev/mods/carryon` is `carryon`.
2. In the GitHub app, open the repository (your own fork, if it isn't yours: see below).
3. Tap **Actions**, then **xbox-horizon**, then **Run workflow**.
4. In **Native mods to build in**, type the ids with commas between them, like
   `appleskin_hzn, carryon, bridgingmod`.
5. Tap **Run workflow**. A build takes 20 to 40 minutes, plus about 10 more with mods named
   (the build first checks the game compiles with them).
6. Open the finished run. Its page lists each mod as **compiled in** or **left out**, with why.
7. Download the `horizon-port-<number>` artifact and install it over the old app, the way you
   install every build. Don't uninstall first: that deletes your worlds.
8. In Sunset's launcher, MODS shows each compiled-in mod as **BUILT IN**. They are on in every
   instance.

To keep the same mods in every build, put their ids in `xbox/native-mods.txt` (one per line,
`#` starts a comment) instead of typing them each time. A run's typed ids add to the file's.

The quicker way, for the owner: press **INSTALL** on a native mod in BROWSE's **NATIVE** tab
and scan the QR code ([MOD-INSTALL.md](MOD-INSTALL.md)). That request starts a build with the
mods in `xbox/mod-builds.txt` plus the new one, and adds the new one to that file once it
compiled in. `xbox/mod-builds.txt` is only that list: builds don't read it (they read
`xbox/native-mods.txt`), so push builds and releases stay without mods. To build by hand with
the same mods, type that file's ids in **Native mods to build in**.

## Your own fork

1. On GitHub, tap **Fork** on `UncHayweird/SunsetUWP`.
2. In your fork, open **Actions** and switch workflows on.
3. Optional: add your own signing certificate as the secrets `XBOX_SIGNING_PFX_BASE64` and
   `XBOX_SIGNING_PFX_PASSWORD` (Settings > Secrets and variables > Actions), so every build has
   the same one. Without them every build gets a new certificate; Dev Mode has installed those
   over each other so far (build 53 was one), keeping the worlds.
4. Then follow "From your phone" in your fork.

## What gets left out

Each mod is made for one Horizon commit, and Sunset's Horizon is a newer one (`0d80655`). On a
PC, Horizon's launcher only builds a mod for its own commit. Sunset tries every mod against its
own Horizon instead and leaves out the ones that don't fit:

- Mods whose edits to the game's code don't fit Sunset's Horizon: a function they change was
  removed or rewritten since the mod was made, or the edit is a kind the tool refuses.
- Mods the game doesn't compile with: the build checks the game with the chosen mods first, and
  leaves out each mod an error comes from, then checks again.
- Mods that change the game's code with `[[native.state]]`, `[[native.loop]]` or `[[internals]]`
  (in their `horizon-mod.toml`): not supported yet.
- Two mods that add game modules with the same names (Trailgrid Maps is a fork of the Minimap
  mod and adds the same four): only the first one listed is built in. The other comes back by
  itself if the first is left out for another reason.
- Mods that need another mod you didn't name (add it to the list), or a mod that was left out.
- Mods whose `Cargo.toml` needs code from outside their package or from git.
- Ids that aren't native mods in the registry, or have no version for 26.3.

A mod that fits can still act differently than on the PC, since the game around its edits is
newer. If one misbehaves, build again without it.

Horizon gives all mods together one picture slot for their own images (`horizon/modimage`,
1024 by 1024): the last mod to draw into it replaces the others' pictures, on a PC too. Eternity
World Map, Universal Viewer and the two map mods all use it, so the build's summary says when
more than one of them is in: use one of them at a time.

Some mods only miss by a line or two: a game function gained an argument, a field changed type,
a function's body moved to a helper. For those, Sunset carries a fix in
`xbox/native-gen/mod-fixes/<id>.toml`: exact text edits of the mod's source or manifest, for one
version of the mod. The build applies all of a fix's edits or none (each old text must be found
exactly once; line endings don't count, since the Windows build's checkout gives the fix files
`\r\n`), and prints `mod fixes: <id>: Sunset's fix applied (...)`. A newer version of the
mod gets no fix, since its author may have updated it; the fix then needs looking at again. Each
file says what changed and why, and the mod's licence still ships with it.

Tried on 2026-12-15 with every registry mod that changes the game's code (54): 52 compile in
together, eight of them with Sunset's fixes (gyro, spider_man, flair, bodymotion,
ironfurnaces_foundry, eternity_world_map, minimap_worldmap_waypoints_reworked, rreturn). Living
Hands has no 26.3 version, and the Minimap mod and its fork Trailgrid Maps add the same game
modules, so only one of the two is in (the Minimap mod when both are named). CI build 44 (the
console build, made on Windows) got the same 52, but wouldn't start on the console: Learn or Die
needs the original Learn or Die German jar for its voices and phrases, and Horizon won't start a
built-in mod without its jar.

Some mods need an original Java jar like that (`[[jar]]` in `horizon-mod.toml`): Horizon reads
assets and data from the exact file the mod pins by its SHA-512 and never runs it. Sunset's
launcher gets them itself: PLAY downloads each jar the built-in and switched-on mods need into the
game's jar folder before the game starts (once; it stays there), from Modrinth by its hash as
Horizon's PC launcher does, or, for jars Modrinth doesn't have, from Sunset's list of their
publishers' own downloads (`xbox/sunset-launcher/src/jars.rs`; Learn or Die's is its official
GitHub release). Each file is checked against the hash its mod pins before it is kept. The Home
card shows the download, and the instances and their mods can't be changed until it ends. Only a
built-in mod's jar must be had: if it can't be, the card says which mod's and PLAY tries again. A
switched-on mod's that can't be had doesn't stop PLAY; the game leaves that mod out, as on a PC,
and the launcher's log says why. The launcher itself starts
without them (it layers no built-in mod's jar), so a console that has never downloaded one still
reaches PLAY; the game, as on a PC, won't start without them. A build leaves out a mod
whose jar is neither on Modrinth nor in the list, since the game couldn't start, and the run's
page says which jar; its log names where each jar comes from (`jars: ...`). Nothing of a jar is
in this repository or the app.

With all of them in, some default keys belong to several mods and set them all off: M (up to
seven map, schematic and other screens), G, H, N, J, K, V, U, R and F8. Change one in the game's
Controls settings where a mod registers it there, or leave out the mods you don't use.

## How it works

- `xbox/native-gen` (run by the workflow's "Choose native mods" step) syncs Horizon's signed
  registry list as the launcher does, downloads each mod's newest version for 26.3, checks its
  size, SHA-256, signature and take-down list (`index::check_file`), and reads its manifest.
- It unpacks the mod's source into `xbox/native-mods/mods/<id>/`, points the mod's SDK paths
  (`.horizon/sdk/api/crates/...`) at this repository's `horizon/crates/...`, and lists the mods
  in the `sunset-native-mods` crate (`Cargo.toml` after `# native-gen: mods`, and
  `src/list.rs`: each mod's `hooks()` and what it was built as). The repository keeps that crate
  empty; only the build machine fills it.
- The game's UWP `main` passes the list to `horizon_game::main_with_native`, which hands it to
  Horizon's mod host, as a PC launcher's native build does.
- Each mod's package goes into the app as `horizon-native-mods/<id>` beside the exe. The game
  reads it again as it starts and refuses to start if one is missing or doesn't match.
- Mods that change the game's code (`[[native.mixin]]`, `[[native.module]]`,
  `[[native.bridge]]`) go through the same tool as on a PC, horizon-mixins, built on the build
  machine from the commit Horizon pins, with Horizon's patch and Sunset's
  (`xbox/native-gen/mixins-sunset.patch`). A PC patches copies of the changed functions into a
  prebuilt game; Sunset compiles the whole game anyway, so the tool's edits are copied into
  `horizon/` on the build machine before the build, and each crate they change gets the crates
  of the mods its edited files call as dependencies. The run's log lists every changed file.
  Nothing is committed.
- What the tool reads is Horizon's source with three things written out first: files pulled in
  with `include!("file.rs")` (put back in their own files after the edit), code under a feature
  no manifest or build turns on (Horizon's test-only `state-digest`, which the tool can't see
  past; the build never compiles it), and the module lists Horizon's build scripts generate.
- Edits to `horizon-mod-render`'s render places (`world_drawn`, `render_needs`, …) can't be made
  in that crate, since the mods use it. Their edited copies are compiled into
  `sunset-native-mods` instead (`src/list.rs`, with the crate's own dependencies) and installed
  in the render places' slots as the game starts (`xbox/native-gen/src/copies.rs`). A mod's
  own crate path in those copies (`::mod_big_nukes::…`, also after `if` or `return`) is reached
  through the list.
- Then `cargo check` of the game and of `xbox/native-mods` with the chosen mods (on the build
  machine's own target, which fails the same way and is quicker). `xbox/native-mods` is checked
  with Horizon's patched crates and lock file, as the build compiles it. An error is traced to a
  mod by its file: the mod's own crate, or a game file its edits change (named items around the
  error narrow it down). That mod is left out, the edits are undone and applied again without
  it. Three kinds of error are Sunset's newer Horizon rather than the mod, and are fixed
  instead: an item, field or type a mod's code uses that Horizon has made private since is made
  `pub` (also when Horizon imports its type under another name, as `title.rs` does `FlatEditor`,
  and a private type the mod only reaches through a public field, as `SuggestionList`); a
  library a mod's code uses in a game crate that Horizon moved to another crate is added to it
  as that other crate names it; and a function a mod's code calls that Horizon now builds
  only for its tests (`Game::hud`) has its `#[cfg(test)]` taken off, with the test-only
  functions it calls in turn (never one with a twin for the game's own build). If such a
  function then doesn't compile, the mods that needed it are left out. A mod whose edit
  targets a test-only function is left out instead: nothing in the game calls it, so the edit
  would never run (a mod fix can point the edit at the function the game runs, as Eternity's
  does).
- With mods named, the build drops `--locked`: their crates aren't in Horizon's lock file.
- `horizon/target/native-edited.txt` lists the files the run changed, so the next run's cache
  rebuilds them even when it doesn't change them (`xbox/tools/ci_mtimes.py`).
- `horizon/target/native-fit.txt` keeps the game items the run made `pub` and the crates it
  added, so the next run applies them all before its first check instead of finding them again
  one round at a time (six rounds, about 30 minutes, in build 57). If the game then fails in a
  way they don't explain, they are dropped once and found again, before any mod is blamed.
- native-gen's own build and horizon-mixins' are kept in a cache of their own (about 14
  minutes a build). A build for a test that needs no native mods can leave "Native mods to
  build in" empty: it skips this whole step.
- Each package carries the mod's licence file; the app ships it unchanged.
