# AlterTV on macOS

This guide covers getting the macOS version (from GitHub or built on your own Mac), installing it, and testing it. The app is signed ad hoc, not with an Apple Developer ID, and is not notarised.

Status: the build and the player are **not verified yet**. Treat each step below as a test, and report what happens.

## 1. What gets built

- Workflow: `.github/workflows/build.yml`, job **macOS** (runs on a GitHub `macos-26` Apple Silicon runner)
- Output: `AlterTV-<version>-macos-arm64.dmg`, uploaded as the artifact `AlterTV-macos-arm64`
- Architecture: Apple Silicon (M1 or later). Intel Macs are not built yet.
- Minimum macOS: 15 Sequoia (`minimumSystemVersion` in `app/src-tauri/tauri.macos.conf.json`). The libraries come from Homebrew's `arm64_sequoia` bottles, which are built for macOS 15; Homebrew has no older arm64 bottles of mpv and FFmpeg.

The workflow does this (shared with the Release workflow through `.github/actions/macos-libmpv` and `.github/actions/macos-check-app`):

1. Downloads the Homebrew bottles listed in `.github/actions/macos-libmpv/bottles.lock` (mpv, MoltenVK and every library they load, each pinned by version and SHA-256) and checks each checksum. Homebrew itself is not used.
2. Copies `libmpv.2.dylib`, `libMoltenVK.dylib` and the libraries they load into `app/src-tauri/vendor-macos/`, rewriting their paths to `@loader_path`.
3. Ad-hoc signs the dylibs (`codesign -s -`). Apple Silicon refuses unsigned code.
4. Checks that no dylib needs a newer macOS (`minos`) than the app's minimum.
5. Runs `npx tauri build --bundles app` with `MACOSX_DEPLOYMENT_TARGET` set to that minimum.
6. Checks the `minos` of every binary in the built app, then loads the bundled libmpv, initialises an idle player with the app's video options (`vo=gpu-next`, `gpu-context=macvk`), runs a Lua script in it, and loads the bundled Vulkan loader and MoltenVK. No video is played in CI.
7. Ad-hoc signs the `.app` bundle, verifies it, and packages it into a DMG.

To update the libraries, run `python3 .github/actions/macos-libmpv/bottles.py lock` (any OS with Python 3 and curl). It resolves mpv from Homebrew's current formulae, downloads the bottles, follows the libraries libmpv and MoltenVK actually load, and rewrites `bottles.lock`. Commit the new lock; CI checks the rest.

## 2. Start a build

The **Build** workflow runs on its own for every pull request into `main` and every push to `main` or a `feat/...` branch. To run it by hand: **Actions → Build → Run workflow**, choose the branch, and click **Run workflow**.

## 3. Download the artifact

Released versions are on the [Releases page](https://github.com/Alteernative/altertv/releases) (`AlterTV-<version>-macos-arm64.dmg`); no sign-in needed. For a build of a newer change:

1. Go to https://github.com/Alteernative/altertv/actions and sign in to GitHub (downloading artifacts needs a GitHub account, even on a public repository).
2. Click **Build** in the left list.
3. Open the newest successful run for the branch you want (`main` for the current version).
4. Scroll to **Artifacts** at the bottom and download `AlterTV-macos-arm64`.
5. Unzip it. You get the `.dmg`.

If the run has a red cross, there is no artifact. Open the run, click the **macOS** job, and copy the last 30 lines of the failing step.

Artifacts are kept for 14 days.

## 4. Install on a Mac

1. Open the DMG and drag **AlterTV** into **Applications**.
2. Because the app has no Apple developer signature, the first launch is blocked. Use one of these:
   - Right-click AlterTV → **Open** → **Open**.
   - Or **System Settings → Privacy & Security → Open Anyway**.
   - Or in Terminal:

     ```sh
     xattr -dr com.apple.quarantine /Applications/AlterTV.app
     ```

An app built on the same Mac (`npx tauri build` there) is not quarantined, so this step is only needed for a downloaded or copied DMG.

### How long it keeps working

There is no expiry. An ad-hoc signed Mac app has no certificate or provisioning profile, so nothing runs out: it keeps working until you replace it. No Apple ID or Xcode account is used, and the 7-day limit of free Apple accounts applies only to iOS, iPadOS and tvOS apps.

Each new build has a different ad-hoc signature, so after an update macOS may ask again for permissions it had granted the old build (for example access to the recordings folder).

## 5. Test checklist

Work through these in order and note the result of each.

1. **Launch.** If it does not open, run this in Terminal and copy the output:

   ```sh
   /Applications/AlterTV.app/Contents/MacOS/altertv
   ```

   A message such as `Library not loaded: libmpv.2.dylib` means the bundled libraries are wrong.
2. **Add a playlist** in Settings and wait for the import to finish.
3. **Live TV.** Open a channel and check that video appears.
4. **Video layering.** Video must show *behind* the app's buttons, menus and the guide, in the preview and in full screen. On macOS mpv draws in its own borderless window, attached behind the AlterTV window; if video ever shows in a separate window, report it.
5. **Player controls:** Esc, full screen, volume, mute, channel list, and the info panel (`I`).
6. **Picture in picture:** in the player press `W` or the picture-in-picture button. The video moves to a small floating window in the bottom-right corner, above other apps and on every desktop, and the main window hides. Drag it to move it, drag an edge to resize it. Moving the pointer over it shows controls: back to AlterTV (top left), play/pause, mute and a volume slider (bottom); the scroll wheel also changes the volume. Click the back button, double-click the video, or click AlterTV in the Dock, to return. The controls are drawn by mpv itself, from `src-tauri/mpv-scripts/pip-controls.lua`.
7. **Movies and episodes:** start one, then stop it.
8. **Catchup** from a live channel.
9. **Recording:** start with `R`, pause, resume, stop. Then open the Recordings view and choose **Show in folder**. It runs `open -R`, which should reveal the file in Finder.
10. **Window close:** the window should hide to the menu bar, and **Quit** should exit.

Please report: the Mac's chip, the macOS version, which steps passed, the exact error text, and a screenshot if the video is missing or covers the interface.

## 6. Provider rule

The provider account allows **one connection at a time**. Do not run AlterTV on a Mac and on another computer with the same account at once. Close other players before testing.

## 7. Known gaps

- Full screen on macOS fills the screen without moving to its own Space (simple full screen), and the green window button zooms instead of entering macOS full screen. macOS full screen would put the video above the interface.
- Intel (x86_64) builds are not produced.
- Clicking the Dock icon reopens the window.
- The app is not notarised. Anyone installing a downloaded DMG must use the steps in section 4.
