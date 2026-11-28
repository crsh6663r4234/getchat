# Muhabbet updates

The installed Windows app checks for updates when it starts, then every six hours. Users can also check from **Ayarlar → Güncellemeler**. When a signed release is available, the app offers to download and install it, then restarts.

Updates use Tauri's signed updater bundles. Keep the private signing key private and backed up: existing installations trust the public key embedded in the app, so replacing or losing the private key breaks future updates.

## Update to Muhabbet 6.0.0

6.0.0 is the release in which GhostChat becomes Muhabbet. It is a normal signed update: the app keeps its identifier, updater key and feed, so installed GhostChat apps and standalone servers update themselves. What changes for people:

- The app is named Muhabbet and has a new interface. Everyone signs up again; accounts, messages and files of GhostChat are not migrated.
- A standalone server starts a new database, `muhabbet.sqlite`. If `GHOSTCHAT_DATABASE` names a GhostChat database, the server leaves that file alone and uses `muhabbet.sqlite` in the same folder, so no one has to edit the server's settings and its self-update succeeds. The release notes say this.
- The desktop's built-in server uses `muhabbet.sqlite` and `muhabbet-uploads` in the app's data folder. `ghostchat.sqlite`, `ghostchat-attachments` and the `GhostChat.*` entries in Windows Credential Manager are never read, written or deleted; they are the way back.
- The server address, the beta channel and start at login that people chose in GhostChat carry over.
- A 6.0.0 app that meets a server still on 5.x (servers update on their own schedule) says so and retries every 30 seconds instead of showing a sign-up that fails.
- Calls are not in phase 1; see [VOICE.md](VOICE.md). 6.0.0 is not published to `main` before they are back.

## Before updating from 4.0.53 or older

Copy this note into the release text of every release until no 4.0.53 or older installation is left:

> **Before updating.** Desktop app 4.0.48 to 4.0.53: the automatic update cannot install (the app closes and does not start again). Download `GhostChat_4.0.54_x64_en-US.msi` from the 4.0.54 release and install it once by hand, with GhostChat closed; later updates install automatically. Standalone server 4.0.53 and older: replace `ghostchat-server-windows-x64.exe` by hand once; from 4.0.54 on the server updates itself.

The release workflow adds the same note to the generated release notes. [TROUBLESHOOTING.md](TROUBLESHOOTING.md#automatic-update-closes-the-app-and-nothing-is-installed) explains the cause.

## Back up before you update

Updates cannot be undone by installing an older version of the server: migrations have no reverse, and an older server binary refuses to start on a database a newer one migrated, because SQLx stops when the database records migrations it does not know. Restoring a backup taken before the update is the only way back. The server, and the desktop app's built-in server, write `<database>.pre-<first pending migration>.bak` (for example `muhabbet.sqlite.pre-0002.bak`) before applying a migration numbered 0002 or higher to a database that already holds data. They stop instead of migrating if the backup cannot be written, and keep the three newest of these backups per database. A new database gets no backup.

Going back from Muhabbet to GhostChat 5.x needs no restore, because GhostChat's files were never touched: install a 5.x build and, for a server, point `GHOSTCHAT_DATABASE` at the old file again.

## The standalone server updates itself

Builds from 4.0.54 on of the standalone Windows server, `ghostchat-server-windows-x64.exe`, update themselves; the desktop app's built-in server never does (the desktop app has its own updater). At startup and every 24 hours the server reads `latest.json` of the latest GitHub release. Only a strictly higher version is installed, never an older or equal one. The server then:

1. downloads `ghostchat-server-windows-x64.exe` and its `.sig` next to the running exe (as `<exe>.new` and `<exe>.new.sig`) and checks the minisign signature with the updater public key built into the server, the same key the desktop updater uses for the MSI. The signed trusted comment must name `ghostchat-server-windows-x64.exe`, so another file signed with that key (such as the MSI) is not accepted as the server. A file whose signature does not match is deleted and nothing changes. The feed's version must be a plain `major.minor.patch` (no `v` prefix, no leading zeros); any other form is refused before anything is downloaded. The `.sha256` file is not trusted on its own. Leftover files under those names are deleted before the download is written. The folder of the server exe must not be writable by other accounts.
2. waits while a call is relayed through the server, for at most 30 minutes. The 6.0.0 server relays no calls (they return in phase 2), so it does not wait.
3. writes a copy of the database, `<GHOSTCHAT_DATABASE>.pre-update.bak` (for example `muhabbet.sqlite.pre-update.bak`), with SQLite `VACUUM INTO`, replacing the copy of the previous update. If it cannot be written, the update stops.
4. stops listening (requests in flight get up to 10 seconds), checks the signature of `<exe>.new` again and that it holds the very bytes verified at download (otherwise it deletes the download, listens again and changes nothing), renames itself to `<exe>.old`, moves the new exe in place, checks those bytes once more and starts it with the same arguments, environment and working directory. It also sets `GHOSTCHAT_EXPECT_VERSION` to the version it installed: the signature covers the file but not its version, so a validly signed exe of another version stops before it opens the database.
5. waits up to two minutes for the new server to answer `GET /health` with the new version. Then the old process exits, and the new one deletes `<exe>.old` once Windows releases it. If the new server does not answer in time, it is stopped, the old exe is put back, the old server listens again, and that version is not tried again until the server restarts.
6. if the new server failed after it had already applied a database migration, the old exe is not put back, because it refuses to start on a database a newer build migrated. The new exe stays in place, the previous one stays as `<exe>.old`, and the old process logs an error and exits with code 1 (a service manager then restarts the exe, which is the new version). To go back instead, stop the server, restore `<exe>.old` over the exe and `<GHOSTCHAT_DATABASE>.pre-update.bak` over the database (delete its `-wal` and `-shm` files first), then start it.

Every step is logged. Turn it off with `GHOSTCHAT_AUTO_UPDATE=false` (also `0`, `no` or `off`) in the server's environment; then replace the exe by hand as before.

The update also applies any new database migrations, with the automatic `pre-<migration>.bak` backups described above.

Servers on 4.0.53 and older (including 4.0.52 and 4.0.53) do not contain the self-updater: replace `ghostchat-server-windows-x64.exe` by hand once with 4.0.54 or newer. From then on the server keeps itself current.

## Update channels: stable and beta

There are two update channels. Both are signed with the same updater key, and both install only a strictly higher `major.minor.patch` than the running version.

- **Stable** (the default) is what `main` releases: the GitHub release marked latest, feed `https://github.com/crsh6663r4234/getchat/releases/latest/download/latest.json`.
- **Beta** is built from the `beta` branch and published as a GitHub *prerelease* tagged `v<version>-beta.<run number>`. Its feed is the `latest.json` of the fixed prerelease `beta`, `https://github.com/crsh6663r4234/getchat/releases/download/beta/latest.json`, which every beta build replaces. A prerelease is never the latest release, so stable installs never see a beta build.

Beta builds reach the opted-in installs before everyone else and may have more bugs. Opt in only on a PC or server where a failed update can be restored from the backups above.

**Desktop.** In **Ayarlar → Güncellemeler**, turn on **Beta güncellemeleri**. The setting is off by default and stored only on this PC. It takes effect at the next update check (**Denetle**, the six-hourly check or the next start); turning it on or off withdraws an update the other channel offered. Turning beta off does not go back to an older version: the app stays on the beta build until stable publishes a higher version.

**Standalone server.** Set `GHOSTCHAT_UPDATE_CHANNEL=beta` in the server's environment (`stable`, the default, when unset or blank). Any other value logs a warning and follows stable. A beta server reads the exe from the prerelease the beta feed names (`release_tag`, which must be `v<version>-beta.<n>` for the feed's version) and applies the same signature, backup and rollback steps as stable.

**Same version on both channels.** The beta workflow does not change the version string; it only publishes it under a prerelease tag. A beta and a stable build of the same version are therefore equal, and the updaters ignore equal versions. A beta build reaches installs only after its version is bumped above the one they run, and a stable release of that same version later is not installed over the beta build (the next higher stable version is).

**Branch flow.** The controller fast-forwards `beta` from `main`; no feature work lands on `beta` directly. Promotion from beta to stable is the same fast-forward of `main` to the tested `beta` commit, which runs the stable release.

## Going back to an older build

Stop the server (or quit the app, including from the tray), keep the current database aside, delete its `-wal` and `-shm` files, copy the backup over the database file and start the older build. Data written since the backup is lost. The server keeps only the three newest `pre-<version>.bak` files per database. A server backup is as sensitive as the server database. Unlike the live database, a backup keeps whatever is later deleted until you delete the file.

## GitHub releases

The source and release workflow are published at [crsh6663r4234/getchat](https://github.com/crsh6663r4234/getchat).

1. In the repository's **Settings → Secrets and variables → Actions**, add a repository secret named `TAURI_SIGNING_PRIVATE_KEY`. Its value is the full contents of the local `crates/desktop/secrets/ghostchat-updater.key` file. Do not commit or share that file. The matching public key is already embedded in `crates/desktop/tauri.conf.json`.
2. Run `node scripts/bump-version.cjs X.Y.Z` (it writes `Cargo.toml`, `crates/desktop/tauri.conf.json` and `Cargo.lock` together), then `node scripts/test-version-sync.cjs`, then push the change to `main`. A matching `vX.Y.Z` release is created automatically.
3. The release workflow ("Release GhostChat"; its release is titled "Muhabbet vX.Y.Z") builds and signs the Windows MSI, creates and publishes a GitHub Release marked as latest, uploads Tauri's `latest.json` updater feed, and attaches a standalone Windows x64 server with its SHA-256 checksum and its updater signature (`ghostchat-server-windows-x64.exe.sig`, made with the same key as the MSI's), which the server's self-updater requires.

Beta builds come from a second workflow, "Release GhostChat beta" (`.github/workflows/release-beta.yml`), which runs for pushes to the `beta` branch that change the same version files. It builds and signs the same MSI and server exe, publishes them as the prerelease `v<version>-beta.<run number>` (never marked latest) at the built commit, and replaces `latest.json` on the fixed `beta` prerelease. It never creates or uploads to a `vX.Y.Z` release. Note that the `beta` tag of the feed release and the `beta` branch share a name; in git commands name them in full (`refs/heads/beta`, `refs/tags/beta`).

For later releases, run `node scripts/bump-version.cjs X.Y.Z` before pushing to `main` (it updates `Cargo.toml`, `crates/desktop/tauri.conf.json` and `Cargo.lock` at once). Keep the same signing key.

Automatic in-app updates apply to the installed MSI, the only desktop download the release publishes.
