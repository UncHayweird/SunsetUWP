# The console prepares its own game files

Signing in doesn't make the game's files. Today they are made on a PC with Horizon's launcher and
uploaded. This is the plan for Sunset to make them on the console, with no PC.

The rules for Mojang's files don't change:
- they come only from Mojang's servers;
- they come only after Microsoft confirms the signed-in account owns Minecraft: Java Edition;
- they go only into the console's own LocalState;
- they are never in this repository, a CI artifact or the package.

## What horizon-prepare does

About three quarters of the game files are Mojang's own files, unpacked in Rust: assets, sounds,
data and the world generation bundles. The rest come from 18 Java exporters and Mojang's data
generator, which run against Mojang's classes. On a PC these run as five or six separate Java
processes:
- the server worker;
- the client worker;
- the command registries;
- the data generator;
- the creative tabs;
- with six or more processors, a second server worker for the blocks.

A UWP app can't start processes. Build 55 showed one Java virtual machine runs inside Sunset's own
process ([JAVA-SPIKE.md](JAVA-SPIKE.md)), but only one per app start.

## The plan, one console test at a time

| Build | Adds | The test answers |
|---|---|---|
| 56 | PREPARE TEST on the launcher's account card: ownership confirmed now; the pinned version JSON, client jar, server jar and libraries downloaded from Mojang into `LocalState\minecraft` (each checked by its SHA-1); horizon-prepare's own import and checks; then one Java virtual machine starts Mojang's code in a class loader per side (server, client with vanilla's entity models, the data generator), and compares the data generator's reports with the PC-made ones | Download size and time; whether several bootstraps live in one process; whether the client classes need native libraries; whether the data generator ends the app or leaves threads; memory |
| 57 | The asset index and the objects horizon-prepare copies, several at once, resuming and retrying; progress on the page | The whole download on the console |
| 58 | horizon-prepare runs whole on the console: its Java steps go to the in-process Java (exporters compiled on the console with the JDK's compiler), each former process in its own class loader on one large-stack Java thread | Every file the same as the PC's; time and memory |
| 64 | First start with no game files: sign-in, download, prepare, then the launcher | The whole flow with a controller, no PC |
| 65 | A cancel button while the files are made, start over, re-prepare after a Horizon update, free space | Failures recovered |
| Later | A release with it | |

Build 56 passed (results in [STATUS.md](STATUS.md#build-56-the-prepare-probe-2026-12-17-passed-on-the-console)):
the three sides ran one after another in one virtual machine, and each class loader was freed.
So the fallback (one Java start per app start, restarting between groups) isn't needed. The
console's `commands.json` differed from the PC's; build 57 found why: the PC's has `/jfr`, which
vanilla registers only when Java has the `jdk.jfr` module, and the console's runtime left it out.
Build 58 adds `jdk.jfr` to the runtime.

Build 57 passed: 5119 asset files (474 MB) downloaded in 24 s and imported in 11 s.

## Build 64: first start with no game files

**Passed on the console in build 66** (build 64's START FRESH TEST couldn't move the open files; see below): the setup screen appeared, made the game files, and restarted into the launcher; PLAY opened a world. The setup run's own log was lost to the restart, so build 68 keeps it as `output-before-restart.txt`.

A console with no game files used to show only Horizon's "files missing" screen, with QUIT.
Sign-in and PREPARE TEST are on the launcher page, which that console never reached. Build 64
puts a setup screen in its place. It shows on the launcher run only, when the folder the host
chose has no `horizon-resources.json`. A folder that has the manifest but is damaged still gets
the old screen. When the files are there, nothing changes.

**What the player sees.** The screen uses the bundled fonts, since none of Minecraft's are there.
The controller uses A and B, the keyboard Enter and Esc, and the mouse can click the buttons.
1. **No Java in this build:** "This build can't make the game files (it has no Java)." The only
   button is (B) QUIT.
2. **Signed out:** the game files come from the player's own Minecraft: Java Edition. Sunset asks
   them to sign in with the Microsoft account that owns it. It then downloads about 0.5 GB from
   Mojang and prepares the files, which takes a few minutes, and the player keeps Sunset open.
   The buttons are (A) SIGN IN and (B) QUIT. An earlier error shows here too.
3. **Signing in:** the microsoft.com/link address, the code and how long it works. The button is
   (B) CANCEL.
4. **Making the files:** this starts right after the sign-in, or at once when the player is
   already signed in, so it carries on after the console ended Sunset partway. The screen shows
   the step and the download's progress. It has no buttons, and B and Esc do nothing.
5. **Done:** "Game files ready. Restarting Sunset…", and the app restarts. The new start finds
   `LocalState\resources` and opens the launcher page, still signed in. If the console couldn't
   keep the sign-in, this screen says so, and the player signs in again after the restart. If the
   system refuses the restart, the screen says to close Sunset and open it again.
6. **Failed:** the reason, with (A) TRY AGAIN and (B) QUIT. TRY AGAIN tries again in place, and
   reuses Java if it already started. Java can start only once per app start, so if it failed to
   start or got stuck, TRY AGAIN restarts the app instead. When horizon-prepare's check finds
   files missing, the screen says so in short, and `output.txt` has the details. When
   Microsoft refuses the account for good, the player is signed out and the screen goes back to
   step 2 with the reason.

**Testing it on a console that has game files.** Java test builds add START FRESH TEST under
PREPARE TEST on the account card. The first press asks; the second writes `LocalState\fresh-start.txt` and
restarts. As it starts, before anything opens them, the host moves the game files to
`LocalState\set-aside\resources-<n>` (two levels down, where the host doesn't look; nothing is
deleted), so the app starts as on a console with no game files. The running app can't move them
itself: Windows refuses to rename a folder holding open files (build 64 tried, and got "Access is
denied (os error 5)"). The request is removed first, so a failed move is tried once; the reason
shows on the account card and in a `Start fresh:` line of output.txt. To go
back to them, move that folder back to `LocalState\resources`.

**Folders** (all in LocalState):
- `minecraft`: Mojang's files, as for PREPARE TEST. They are checked by SHA-1 and kept, so a
  second run downloads only what is missing.
- `prepare\root`: horizon-prepare's version folder and its scratch files (`.local`), as for
  PREPARE TEST.
- `prepare\resources`: the game files while they are made. It isn't directly in LocalState, so the
  host never takes a half-made folder for the game's. A run that stops keeps it, and the next run
  reuses what it can.
- `resources`: when horizon-prepare's own check finds nothing missing, the empty `resources`
  folder the host made is removed and `prepare\resources` is renamed to it. The game then finds
  it at the next start. If `resources` holds files but no manifest, Sunset leaves it alone and
  says so at once, before the sign-in or any download.

**Series S / graphics problems.** If the setup screen loses the graphics device in its first
frames, Sunset restarts itself with safe graphics, and shows a "couldn't draw" screen if even
those fail: see [SERIES-S.md](SERIES-S.md), which also says how to clear it.

PREPARE TEST is unchanged. Once first start has made `LocalState\resources`, PREPARE TEST compares a
fresh run with those files.

This needs a `java=true` CI build: a release can't include Java yet.

**Left for build 65:** a cancel button while the files are made, start over, preparing again after a Horizon update, a free-space
check, and deleting the scratch files (`prepare\root\.local\minecraft`) afterwards.

## Build 63: horizon-prepare passed on the console; the differences by folder

Build 62 ran horizon-prepare whole on the console in 67 s, with no PC: both exporter compiles, the 17 exporters on two workers, the two isolated exporters, and vanilla's data generator. The whole test took 145 s; Java's heap peaked near 540 MiB and the app near 1.9 GiB. Compared with the PC's files: 28021 the same (530 MB), 148 different, none only on the console, and 2 only on the PC (`.last-used` and `horizon-data.bin`, which the game writes when it starts, not horizon-prepare).

Of the 41 differences named, 40 are language files and their entry in `asset-index.json`. Both copies of the index are the same size, but their hashes for the languages differ, and the text shows newer translations on the console. Mojang updated the translations after the PC's copy was made, so these differences come from Mojang, not the console. The other 108 weren't named. The report now counts every difference by folder and names the files in the smallest folders first, so a few odd files can't hide behind a folder that changed throughout.

**Build 63 passed on the console.** horizon-prepare ran again in 13 s, on top of build 62's files. The 148 differences by folder: `assets/minecraft/lang` 142, the top folder 5, `assets` 1. The 142 language files and `asset-index.json` carry Mojang's newer translations. The other five are the same size on both sides and differ only in ways that change from run to run or from checkout to checkout:

- `assets/pack.mcmeta`: the same languages listed in another order.
- `block-behaviours.json`: the name of a Java lambda class, which holds a memory address (`$$Lambda/0x…`).
- `creative-inventory.json`: the same tags listed in another order.
- `render-definitions.json`: each block's keys in another order; the exporter fills them with `Map.of`, whose order Java picks at random in each run.
- `horizon-resources.json`: `exporter_sha256`, the hash of `VanillaHeightmapOracle.java`. The PC's copy of that file comes from a Windows checkout (its line endings can differ), the console's from the package CI builds. horizon-prepare only compares it with the console's own earlier value, to know when to export again.

So the console makes the same game files as the PC. This phase passed.

## Build 62: javac lists the source folders itself

Build 61 passed exit 3: javac ran on the console and compiled the exporters' named files against Mojang's jars. It then stopped on `cannot find symbol` for sibling classes on the source path (`ParityData`, `VanillaMovementRegistryOracle`, `VanillaCuboidModelOracle`). Its file checks show the console refuses every real-path lookup the test tried: under LocalState (jars, output folder) as well as the package folder. On Windows, javac lists a package folder only after it compares the folder's name with its real path (`caseMapCheck` in `JavacFileManager`). If that lookup fails, javac treats the folder as empty, so no folder on the source or class path showed any file.

The Java host's file manager now lists the folders itself and adds those files to javac's list, each once. Jars and the runtime's modules are still left to javac. `-Dsunset.javac.ownListingOnly=true` ignores javac's own folder listing, which repeats the console case on a PC. With it, a compile across packages through `-sourcepath` passes; with no folder listing at all, it fails the same way as on the console. A failure's summary line now names javac's first error rather than its first warning. Closing javac's files now goes on past a refused jar, so every class-path jar is let go at once.

## Build 61: javac without --release (build 60 cancelled; 61 has its checks too)

Reading JDK 25's source points to one cause of exit 3. `--release 25` makes javac open `lib/ct.sym` as a zip file system. When javac closes it, `ZipFileSystemProvider.removeFileSystem` calls `toRealPath()` with nothing to catch a failure. On Windows that call looks up each folder from the drive's root down (`FindFirstFile` on each one, and `GetFinalPathNameByHandle` where a folder is a link), and the console refuses that above the package folder. javac then reports `Fatal Error: Cannot close compiler resources` and returns exit 3, after it has already compiled everything. The Java host now:
- turns `--release N` into `-source N -target N`. That still compiles for this runtime's own version, but against `jrt:/` instead of `ct.sym`.
- runs javac through the compiler API and closes its file manager itself. If closing the class-path jars fails, that is reported and not fatal. Their zip file systems make the same real-path lookup on close.

If build 60's file checks show that real paths under LocalState are refused too, javac's package listing (`caseMapCheck`) and file-name checks (`isNameCompatible`) will also need a way around.

## Build 60: javac's own words

Build 59 passed the folder lookup: horizon-prepare imported the game, copied the assets and wrote the world generator's bundle. Then javac stopped with exit 3, which means an I/O error, a fatal error or running out of memory, not a compile error. Its message went only to the javac logs on the console. The Java host now:
- puts the head of javac's output in output.txt, and names its exception line in the failure;
- after a failure, tries the file operations javac's file manager makes (`jrt:/`, the real path of `lib/modules`, the first class-path jar's real path and its zip file system, the real path of the output folder) and reports which ones the console refuses.

## Build 59: build 58 again, with two console fixes

Build 58 stopped as soon as horizon-prepare started: `prepare\root: Access is denied`.
- **The refusal.** horizon-prepare calls `fs::canonicalize` on the root (`reuse_verified`, `same_dir`). The Xbox refuses that for app folders, as it does for the game's own folders (`prepared_files::canonicalize`). horizon-prepare now has `real_path`: on UWP, any failure except a missing path falls back to `std::path::absolute`.
- **The next one, found by review.** `VanillaCommandParseOracle` and `VanillaCreativeTabsExporter` load vanilla's data pack. Vanilla finds it from `data/.mcassetsroot`, and inside a jar Java opens the jar as a file system. Its zip provider first calls `toRealPath()`, which walks the folders from the drive root, and the Xbox is expected to refuse that the same way. Under a Java host, these two now get the server jar's `data/` tree as files (`.local/server-data`, extracted once per jar), placed ahead of the jar on their class path. Vanilla then finds a `file:` root and opens no zip file system. The PC path is unchanged.
- **Known and harmless.** Mojang's log4j config writes `logs/latest.log` relative to the process's folder, which is the read-only package folder. log4j reports an error for each class loader and keeps logging to the console.

## Build 58: horizon-prepare whole on the console

PREPARE TEST now runs horizon-prepare itself, as a PC's launcher does, after the downloads:
1. **Ownership, jars, libraries and assets** from Mojang, as in builds 56 and 57. An asset failure
   now stops the test (the preparation needs them).
2. **The version folder** (`LocalState\prepare\root`): the pins (`research-lock.json`) and
   horizon-prepare's exporter sources (Horizon's own Java, LGPL; no Mojang code), copied from the
   package's `java\horizon`.
3. **Java starts** in Sunset's process and stays, on its own thread with a 64 MiB stack, until the
   app ends; a second test in the same app start uses it.
4. **horizon-prepare** (`prepare_with_progress`, with its import), into
   `LocalState\prepare\root\.local\horizon-client\26.3`, never the folder the game plays from.
   Its Java steps go to `sunset.prepare.Host` instead of Java processes (horizon-prepare's
   `JavaHost`):
   - **javac** in the same Java (the runtime now has `jdk.compiler`), compiling the exporters
     against the console's own jars;
   - **each exporter worker** in a class loader of its own, bootstrapped once and closed when its
     lane is done (`PrepareWorker.start` and `task`);
   - **each one-off Java run** (the command parse and creative tab exporters, the validate run and
     Mojang's data generator) in a class loader of its own, dropped when it returns.

   One Java thread runs them one at a time, and horizon-prepare runs its Java lanes (server,
   client, reports) one after another, so only one side's Mojang state is in the 2 GiB heap at
   once; its copying lane runs beside them. A call over an hour is given up, as on a PC. The
   exporter sources are packed with LF line endings, as git holds them. The card shows the
   percent and the step.
5. **The sounds**, as the PC's launcher copies them after a preparation.
6. **The comparison:** every file made is compared byte for byte with the PC-made folder in
   LocalState (logs aside). `output.txt` gets the counts, each different file with where it
   first differs, and the files only one side has.

## Build 57: the asset download

PREPARE TEST now goes on after the jars:
1. **The asset index** the pinned version JSON names (from `piston-meta.mojang.com`, checked by
   the SHA-1 the version JSON gives), into `LocalState\minecraft\assets\indexes`.
2. **The objects horizon-prepare copies** from it (`horizon_prepare::indexed_asset_wanted`): the
   sounds, the title panorama, the fonts, the built-in packs (Programmer Art, High Contrast) and
   the languages. Each comes from `resources.download.minecraft.net` into `assets\objects`, the
   official launcher's layout, checked by size and SHA-1. Eight download at once; each is tried
   three times; after 16 failed files it stops. A file already there and right is kept, so
   pressing it again goes on where it stopped. The card shows the percent, the MB and the files.
3. **horizon-prepare's own import** of each kind (`add_assets`: sounds, panorama, fonts, packs,
   languages) into the test's resources folder (`LocalState\prepare\root\.local\horizon-client`),
   never the one the game plays from.

Then Java runs as in build 56, even when an asset step stopped (the test then ends with that
reason). Where `commands.json` differs from the PC's, the log gives both
sizes, their line endings, the first differing byte and a little text around it.

## Build 56: what PREPARE TEST does

1. **Ownership:** it asks Microsoft and the Minecraft services, now, whether the signed-in account
   owns Java Edition (`account::confirm_ownership`). The proof is held only in memory and isn't
   kept, and the downloader needs it.
2. **Download:** `mojang::download` fetches from Mojang's hosts only, over https:
   - the version JSON pinned in `horizon/research-lock.json`;
   - the client jar and the server jar, both pinned;
   - the client libraries for Windows x64.

   Files go into `LocalState\minecraft` (the official launcher's layout), and the server jar into
   `LocalState\minecraft\server-jars`. Each is written beside its place, checked by SHA-1 and
   size, then moved in. A file already there and right is kept.
3. **Import:** horizon-prepare's own `artifacts::import` and `verify` copy and check the files into
   `LocalState\prepare\root\.local\minecraft\26.3`, as on a PC. That includes the server bundle's
   inner jar and libraries, checked against its own lists.
4. **Java:** the packaged runtime starts once in the app's process (`java_vm`), on a thread with a
   64 MiB stack, with a 2 GiB heap and 6 processors. `Probe.run` (`xbox/prepare-java`, which names
   no Mojang class) runs three steps:
   - **server:** a class loader over the server side, then Mojang's version detection and bootstrap;
   - **client:** a second class loader over the client side, the same bootstrap, then vanilla's
     entity model layers (the client exporter's first step);
   - **data generator:** a third class loader running Mojang's data generator `--reports`. It then
     compares `registries.json` and `commands.json` with the PC-made ones in LocalState, when they
     are there.

   After each step it logs the heap, the classes loaded and unloaded, and the threads.

The virtual machine stays in the app until it restarts (it isn't destroyed, because that waits
for every thread Mojang's code leaves running). Once Java has started, PREPARE TEST needs an app
restart to run again; a stop before Java (a network error, say) can be retried at once. The
button shows only in builds made with `java=true` (the runtime and `sunset-prepare.jar` are in
the package), never in a release, and it checks for Java before downloading anything. If the
ownership check makes Sunset forget a refused sign-in, the card shows SIGN IN again.
