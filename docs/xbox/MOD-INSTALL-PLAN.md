# Plan: INSTALL for native mods

Agreed on 2026-12-18. Work starts after the prepare builds (59–61) unless asked for sooner.

## What the user sees

1. In BROWSE, a native mod that isn't built in shows **INSTALL**.
2. INSTALL shows a QR code, and under it the issues address and the mod id to type in by hand (there is no short link: the console can't make one). The console holds no GitHub token, so the phone does the GitHub part.
3. The phone opens a pre-filled GitHub request (an issue form) on this repository naming the mod.
4. A workflow reads the request:
   - It starts a build with every mod in the build list (`xbox/mod-builds.txt`, a file committed to the repository) plus the new one, and comments on the request with the build number.
   - When the build is done it comments again. Only if the build reports the mod compiled in does it add the mod to the build list and say where the artifact is; otherwise it says why and nothing is committed.
5. The user installs the new build through the Device Portal, as an update to the installed app. It has the same package identity, so LocalState stays: sign-in, game files, worlds, options and existing instances.
6. On the next start the launcher sees a built-in native mod that it hasn't offered before. It offers to make a **new launcher instance** with that mod switched on.
   - The new instance gets its own mods, worlds and options.
   - Existing instances stay exactly as they were, with the new mod off.
   - The user can say no and switch the mod on in any instance later from MODS.

## Instructions to write

- A short page, `docs/xbox/MOD-INSTALL.md`, phone-readable: open the request, wait for the build, download the artifact, install as an update in the Device Portal, start Sunset, accept the new instance.
- The same steps shown on the console next to the QR code, in three lines.

## Rules this keeps

- No token on the console; the phone's own GitHub sign-in files the request.
- Only mods the converter can build. A mod that isn't in the mod registry, fails the native check or doesn't compile with the build is left out, and the request says why.
- No third-party jars in the repository or the package. Only the generated native code is built in, as today.
- The update installs over the app; it never asks the user to uninstall, which would delete LocalState.

## Where the code goes

- `xbox/sunset-launcher/src/instances.rs`: "offered" record of built-in native mods, and making an instance with one mod on.
- `horizon-client` title `sunset_launcher.rs`: the INSTALL button, the QR screen and the new-instance prompt.
- `.github/workflows/`: an issue-triggered workflow (`mod-request.yml`) that dispatches `xbox-horizon.yml` with the build list plus the new mod; `xbox-horizon.yml`'s `notify` job edits the build list after the mod compiled in and answers the request. Steps for the phone: [MOD-INSTALL.md](MOD-INSTALL.md).
