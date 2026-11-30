# Checking the installers, signing and updates (milestone 7)

**Status:** not run yet.

## In short

- Milestone 7 adds Wren's two installers (a per-user setup anyone can run, and an MSI for
  administrators), code signing, checksums, and in-app updates.
- The computer already checked a lot (see the end): CI installs, upgrades and uninstalls
  Wren on a throwaway Windows profile on every build. What is left needs a person: how the
  setup windows look, Windows' own Settings › Apps, a real certificate and a real update.
- **Time needed:** about 30 minutes, plus check E once two releases exist.

Write the result of each check in the table at the end: **Pass**, **Fail** or **Skipped**,
with a short note about anything odd.

## Before you start

The installers come from CI: on the latest green run of the pull request or `main`, download
the **wren-installers** artifact and unzip it. CI signs them with a test certificate that only
the CI machine trusts, so on your PC Windows will call them unsigned (check D is about real
signing).

**These checks install Wren into your own Windows account.** Uninstall it at the end (check C)
if you do not want to keep it. Your data folder `%LOCALAPPDATA%\Wren` is kept unless you tick
"Delete the application data".

## A. Per-user setup (5 to 10 minutes)

1. Run `Wren_<version>_x64-setup.exe`. SmartScreen may warn ("unrecognised app") because the
   file is not signed with a real certificate yet: More info › Run anyway.
2. Look at every page of the wizard at your normal display scaling, then (if you can) at 150%
   or more, and with a high-contrast theme (Settings › Accessibility › Contrast themes):
   text sharp, nothing cut off, buttons readable (I4).
3. Use only the keyboard (Tab, Space, Enter) to get through it. The folder page suggests
   `C:\Users\<you>\AppData\Local\Programs\Wren`.
4. On the last page, leave "Run Wren" ticked and finish. Wren starts.
5. Open a **new** terminal and run `wren-cli status`. Expected: it answers (Wren is running).
   `where wren-cli` shows `...\Programs\Wren\bin\wren-cli.exe`.
6. Start menu: "Wren" is there. Settings › Apps › Installed apps: "Wren", with its version.

## B. Updates screen (2 minutes)

1. In Wren, Settings › About: an **Updates** row says "You have Wren <version>." and offers
   **Check for updates**; below it, **Check for updates once a day** is off.
2. Press Check for updates. Until a release is published on GitHub, expected: a message that
   it could not check (there is no `latest.json` yet), with no crash and nothing installed.
3. Optional, administrators: create the DWORD `DisableUpdates` = 1 under
   `HKEY_CURRENT_USER\SOFTWARE\Policies\Wren` (regedit), restart Wren (tray › Quit, start it
   again). The Updates row now says your organisation turned update checks off, with no
   buttons. Delete the value afterwards.

## C. Uninstall from Windows Settings (3 minutes)

1. Settings › Apps › Installed apps › Wren › Uninstall. Wren closes if it is running.
2. Leave "Delete the application data" unticked. Finish.
3. Expected: Wren is gone from the Start menu and from Installed apps; a new terminal's
   `where wren-cli` finds nothing; right-click on an MP3 has no "Transcribe with Wren";
   `%LOCALAPPDATA%\Wren` (your settings and history) is still there.
4. Run Wren's setup again and uninstall again, this time **ticking** "Delete the application
   data": `%LOCALAPPDATA%\Wren` is gone afterwards. (Skip this if you want to keep your
   history.)

## D. Real code signing (when the certificate exists)

1. Add the certificate to GitHub as described in `docs/rewrite/decisions/release.md` (a
   `.pfx` as `WREN_SIGN_PFX_BASE64` and `WREN_SIGN_PFX_PASSWORD`, or `WREN_SIGN_COMMAND`).
2. Run the **Release** workflow by hand (Actions › Release › Run workflow) and download
   **wren-release-build**.
3. Right-click the setup › Properties › Digital Signatures: your organisation's name, "This
   digital signature is OK", and a timestamp. Same for `wren.exe` and `bin\wren-cli.exe` after
   installing.
4. Running the setup shows your organisation as the publisher in the SmartScreen or UAC
   prompt (SmartScreen may still warn until the certificate builds reputation).

## E. A real update (once two releases are published)

1. Add the updater key to GitHub (`decisions/release.md`, "The updater key").
2. Install the older release. Publish the newer one (not as a pre-release).
3. In the older Wren: Settings › Check for updates → "Wren <new> is available" → Install and
   restart. A small progress window appears; Wren starts again on its own.
4. Settings › About shows the new version. Start with Windows, "Transcribe with Wren" and
   `wren-cli` still work; history is still there.

## Already checked by the computer

On every CI run (`scripts/test-installer.ps1` on a throwaway Windows profile, with a test
certificate the runner trusts):

- An older version installed, running, then upgraded silently: it was closed, the new
  version registered, settings, start with Windows and the PATH kept.
- The user PATH, set to contain `%VARIABLES%`, an empty entry, a folder with spaces and a
  trailing `;`, came back byte for byte, still REG_EXPAND_SZ, after install, upgrade and
  uninstall; `bin` added exactly once (S1).
- `wren-cli` from that PATH found the installed copy, ran without the engine DLLs on the PATH,
  and transcribed a recording with the bundled model.
- The installed `wren.exe` started, answered `wren-cli status`, and pointed "Transcribe with
  Wren" at itself.
- Every installed `.exe` and `.dll` and the installers had valid signatures (S6, test
  certificate).
- The quiet uninstall (`QuietUninstallString`) waited, returned 0, removed the PATH entry,
  Explorer verb, start with Windows, Start menu entry and Installed apps entry, kept the data
  folder, and the folder itself disappeared afterwards (I2, I3, S2).
- `/D=` with a trailing backslash and a folder with spaces (I1); `/D=` naming a drive root (a substituted drive) left the root empty and installed to the usual folder.
- `/DELETEAPPDATA` deleted the data folder, and did not follow it when it was a junction.
- The MSI installed per machine, put `bin` on the system PATH once without changing other
  entries (one with a `%VARIABLE%`), and uninstall restored the system PATH exactly.

On the owner's PC in the M7 session (see the status table in `docs/rewrite/PLAN.md`).

## Results

| Check | Result | Notes |
| --- | --- | --- |
| A1–A3 Setup wizard: look, scaling, contrast, keyboard (I4) | | |
| A4–A6 Wren runs, `wren-cli` on the PATH, Start menu, Installed apps | | |
| B1–B2 Updates row, Check for updates | | |
| B3 Policy turns updates off | | |
| C1–C3 Uninstall from Settings keeps data | | |
| C4 Uninstall with "Delete the application data" | | |
| D Real certificate | | |
| E Real update | | |
