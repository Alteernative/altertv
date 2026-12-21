# AlterTV on macOS

This guide covers building the macOS version on GitHub, installing it on a Mac, and testing it. It is for personal use and sharing with friends. The app is not signed with an Apple Developer ID and is not published.

Status: the build and the player are **not verified yet**. Treat each step below as a test, and report what happens.

## 1. What gets built

- Branch: `feat/macos`
- Workflow: `.github/workflows/macos.yml` (runs on a GitHub `macos-26` Apple Silicon runner)
- Output: `AlterTV-<version>-macos-arm64.dmg`, uploaded as the artifact `AlterTV-macos-arm64`
- Architecture: Apple Silicon (M1 or later). Intel Macs are not built yet.

The workflow does this:

1. Installs `mpv` and `dylibbundler` with Homebrew.
2. Copies `libmpv.2.dylib` and its dependencies into `app/src-tauri/vendor-macos/`, rewriting their paths to `@loader_path`.
3. Ad-hoc signs the dylibs (`codesign -s -`). Apple Silicon refuses unsigned code.
4. Runs `npx tauri build --bundles app`.
5. Ad-hoc signs the `.app` bundle, verifies it, and packages it into a DMG.

## 2. Start a build

Either:

- **Automatic:** push a commit to `feat/macos`. The workflow starts on its own.
- **Manual:** on GitHub, open **Actions → macOS build → Run workflow**, choose branch `feat/macos`, and click **Run workflow**.

## 3. Download the artifact

1. Go to https://github.com/Alteernative/altertv/actions (sign in; the repo is private).
2. Click **macOS build** in the left list.
3. Open the newest run for `feat/macos`.
4. Scroll to **Artifacts** at the bottom and download `AlterTV-macos-arm64`.
5. Unzip it. You get the `.dmg`.

If the run has a red cross, there is no artifact. Open the run, click the **build** job, and copy the last 30 lines of the failing step.

Artifacts are kept for 90 days by default.

## 4. Install on a Mac

1. Open the DMG and drag **AlterTV** into **Applications**.
2. Because the app has no Apple developer signature, the first launch is blocked. Use one of these:
   - Right-click AlterTV → **Open** → **Open**.
   - Or **System Settings → Privacy & Security → Open Anyway**.
   - Or in Terminal:

     ```sh
     xattr -dr com.apple.quarantine /Applications/AlterTV.app
     ```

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
- Clicking the Dock icon reopens the window; a dedicated menu bar icon is not set up.
- The app is not notarised. Friends must use the steps in section 4.
