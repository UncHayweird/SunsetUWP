# Install a native mod from your phone

For the repository owner. A native mod has to be built into Sunset, so one request makes one
new build. Content mods and code (WebAssembly) mods don't need this: BROWSE's **MODS** tab
installs them on the console. A code mod asks you first: press A to install, B to go back.

**Once, first:** the repository's Issues must be on, or the QR code opens a 404 page. On
GitHub, open the repository's **Settings**, then **General**, scroll to **Features** and tick
**Issues**.

1. On the console, open BROWSE, then the **NATIVE** tab, and press **INSTALL** on the mod.
   Scan the QR code with your phone. (Or open `github.com/UncHayweird/SunsetUWP/issues/new/choose`,
   pick **Install a native mod** and type the mod id shown on the console.)
2. Sign in to GitHub as the owner and tap **Submit**. Requests from anyone else are ignored.
3. In a minute the request gets a comment: **Build N started**, with a link.
4. Wait for the next comment, about an hour later.
   - **Built in**: go on to step 5.
   - **couldn't be built in**: it says why. Nothing changed; you're done.
   - **cancelled** or **failed**: nothing changed. The request stays open, and the next
     request's build carries it too. Close it if you don't want the mod any more.
5. Open the run link, download the artifact **horizon-port-N** and unzip it.
6. In the Device Portal, under **Apps**, install `HorizonPort_0.2.N.0_x64.appx` with
   `Dependencies/x64/Microsoft.VCLibs.x64.14.00.appx`, as an update. Never uninstall first:
   that deletes your worlds.
7. Start Sunset and say **YES** to the new instance with the mod on. Your other instances keep
   their mods as they were; you can switch the mod on there later in MODS.

A mod that changes the game itself is on in every instance; the console says so.

## How it works

- The form (`.github/ISSUE_TEMPLATE/mod-install.yml`) runs `.github/workflows/mod-request.yml`.
  It checks the id, then starts xbox-horizon with every mod in `xbox/mod-builds.txt`, the mods
  of your other open requests and the new one, with Java (as console builds have). Each build
  carries every mod built in so far, so an update never takes one away.
- The build's last job comments on each request it carries. Only when a mod compiled in does
  it add the id to `xbox/mod-builds.txt` (a commit to main, which starts no build).
- The build names the mods it was requested for (`requested.txt` in `horizon-native-mods`), so
  on its first start the launcher offers a new instance for those only. A build without native
  mods (a push build) changes nothing in the launcher's record.
- The `mod-install` label is made by the workflow the first time, if it doesn't exist; the
  workflow also recognises the form without it.
- A newer request cancels an older one still building. The newer build carries the older
  request's mod (it's still open) and answers it; the cancelled build only says it was
  cancelled. Your own pushes don't cancel a request's build.
- A request build has native mods, so it can't be a release.
