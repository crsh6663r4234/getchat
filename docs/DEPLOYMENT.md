# Server deployment

## VDS üzerinde çağrıları açma

Sunucu işleminin ortamına `GHOSTCHAT_MEDIA_ADVERTISE_IP` olarak istemcilerin ulaşabildiği medya sunucusunun IP adresini girin ve sunucuyu yeniden başlatın. NAT kullanıyorsanız aynı numaralı UDP ve TCP portlarını bu makineye yönlendirin. Varsayılan port `38242`; `GHOSTCHAT_MEDIA_UDP_PORT` değiştirilirse iki taşıma da yeni portu kullanır. Windows ve sağlayıcı güvenlik duvarında yalnızca bu medya portunu **UDP ve TCP** için açın. Windows ilk çalıştırmada ağ erişimi sorarsa sunucunun kullanıldığı ağ profilini seçin.

Arayüz ve sohbet için Caddy mevcut HTTPS adresini kullanmaya devam eder. HTTP hizmeti `127.0.0.1` üzerinde kalabilir. Medya hizmeti ilan edilen adresin ailesindeki arayüzleri dinler. İsteğe bağlı `GHOSTCHAT_MEDIA_BIND_IP` ile yerel medya arayüzünü seçebilirsiniz. Yerel testlerde ilan ve bağlama adresini `127.0.0.1` yapın.

Tarayıcı ICE bağlantı kontrolleriyle UDP veya TCP yolunu seçer. TCP yedeği için istemci medya sunucusuna doğrudan TCP bağlantısı açabilmelidir. Cloudflare Quick Tunnel tek başına bu portları taşımaz. Böyle bir tünel sohbet ve çağrı davetlerini taşır; ses ve ekran için ayrıca erişilebilir medya portu gerekir.

Muhabbet (the new name of GhostChat from 6.0.0) needs a reachable server for communication between separate computers. The desktop's embedded server is loopback-only and private to that Windows device; its database is `muhabbet.sqlite` in the app's data folder and its uploads are in `muhabbet-uploads` there.

## Temporary free demo from a Windows PC

For a no-cost test with friends, run `scripts/start-free-demo-server.ps1` from PowerShell. If `cloudflared` is missing, the script downloads the official Windows binary and checks Cloudflare's published SHA-256 before running it. When no server is healthy, it downloads the latest standalone GhostChat server release, checks its published SHA-256, and starts it. A server started by the script stores its SQLite database (`muhabbet.sqlite`) under `%LOCALAPPDATA%\GhostChat\shared-server` (the folder keeps its old name). A `ghostchat.sqlite` from GhostChat in that folder is left untouched. It then opens a Cloudflare Quick Tunnel to the loopback-only API. Keep the script window and the host PC online. The generated `https://…trycloudflare.com` URL is copied to the clipboard; paste it in **Settings → Server address** on each client.

This is a temporary test setup, not a permanent or unlimited host. Quick Tunnel URLs change when the tunnel restarts, stop working when its process exits, have no uptime guarantee, and currently allow at most 200 in-flight requests. Anyone who gets the URL can attempt to create an account. Traffic passes through Cloudflare, which terminates TLS: messages and files are readable there; do not use this path for sensitive conversations. Call media needs a separately reachable port (see [VOICE.md](VOICE.md)). For a stable address or sustained public use, deploy to a managed host and reverse proxy with HTTPS. Cloudflare's [Quick Tunnel documentation](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/) describes its limits.

The free PC-hosted setup cannot run while the host is asleep or offline. The launcher checks server health and `GET /api/info`, so it reports when a healthy server on that port is still an older GhostChat build. Stop the current demo script with Ctrl+C and run it again to load the latest server; the SQLite database stays under `%LOCALAPPDATA%\GhostChat\shared-server`, and the public URL will change. There is no genuinely unlimited free cloud server; free hosting tiers impose resource and availability limits.

## Build the Windows installer

From `crates/desktop`, run the Tauri CLI with WiX 3 installed:

```powershell
tauri build --bundles msi
```

The MSI will be written below `target/release/bundle/msi`. The application and installer need an Authenticode signature from a publisher certificate before distributing them broadly. Released MSIs are Authenticode-unsigned unless the signing gate in [RELEASE_SECURITY.md](RELEASE_SECURITY.md) is configured; they always carry the updater signature.

## Prepare the host

1. Download the standalone server asset for your platform from GitHub Releases, or build `ghostchat-server` with Rust (SQLite is bundled in this workspace build). The automated release currently publishes the Windows x64 server binary.
2. Create a service account and a private data directory writable only by that account.
3. Set `GHOSTCHAT_DATABASE` to an absolute path inside that directory (default `muhabbet.sqlite` in the working directory). If it names a GhostChat database (a file with a `conversations` table), the server opens it once, read-only, to recognise it (it looks for the `conversations` table) and never writes or deletes it: it logs this in Turkish and English and uses `muhabbet.sqlite` in the same folder instead, so a server that still has its old setting starts and updates itself. The read-only open does not change the file, so it stays byte for byte as it was; it is the way back.
4. Run the server behind an HTTPS reverse proxy or tunnel and permit public traffic only to the proxy's TLS port; do not expose the raw application port (keep it blocked in the VDS firewall). **The proxy must reach the server over a loopback or private address and must set `X-Forwarded-For`.** The sign-up limit (10 per hour per client address) and the failed key-login limit (10 per 10 minutes per client address) count by client address ([PROTOCOL.md](PROTOCOL.md), "Client IP"). The server trusts `X-Forwarded-For` (then `CF-Connecting-IP`, then `X-Real-IP`) only when the connection comes from a loopback or private address. Put the proxy on the same machine and set `GHOSTCHAT_BIND=127.0.0.1:38241`, or on a private network and bind the private address. A proxy that reaches the server from a public address is not a supported setup for the limits: its connections are not trusted for the headers, every user counts as the proxy's address, and the limits then block everyone together after ten sign-ups. A Cloudflare Quick Tunnel run on the server machine connects from loopback and works. The standalone server's default, `GHOSTCHAT_BIND=0.0.0.0:38241`, listens on every interface: keep the port closed to the internet and open only to the proxy.
5. Optional: set `GHOSTCHAT_INVITE_CODE` to require a code at sign-up. Unset or blank means open sign-up; anyone who reaches the server can create an account. The app asks for the code when the server says it needs one.
6. In the app on each computer, set the server address to the public `https://` URL (**Ayarlar → Sunucu adresi**). The WebSocket endpoint upgrades from HTTPS to WSS automatically.
7. Back up SQLite using a SQLite-aware online backup tool, or stop the service cleanly before copying the database; copy `muhabbet-uploads` with it. Protect backups as readable private-message data.

## Upgrading the server

Back up before every upgrade. Migrations are one-way: there are no reverse migrations, and an older server binary refuses to start on a database a newer one migrated, because SQLx stops when the database records migrations it does not know. Restoring a backup is the only way back.

Muhabbet's migrations start at `0001`. Before applying a migration numbered `0002` or higher to a database that already holds data, the server writes `<database>.pre-<first pending migration, four digits>.bak` in the same directory (for example `muhabbet.sqlite.pre-0002.bak`) with SQLite `VACUUM INTO`. An existing backup is not overwritten, a new database gets none, and the server exits with an error, without migrating, if the backup cannot be written (for example a full disk or a read-only directory). After a new backup has been written, older `pre-<version>.bak` files of the same database are deleted so that the three newest (by version) remain; a failed backup deletes nothing. Copy a backup elsewhere if you need it for longer. The backups contain the same private data as the database; protect them the same way.

To go back: stop the service, move the current database and its `-wal` and `-shm` files aside, copy the `.bak` file to the database path, and start the older binary. Data written since the backup is lost. Run the same version on the server and the desktop apps.

Going back from 6.0.0 to GhostChat 5.x needs no restore: the GhostChat database was never touched. Install the 5.x build again and point `GHOSTCHAT_DATABASE` at the old file. Accounts and messages made in Muhabbet are not in it.

## Server self-update (Windows)

The standalone `ghostchat-server-windows-x64.exe` of builds from 4.0.54 on updates itself from the signed GitHub releases at startup and every 24 hours; [UPDATES.md](UPDATES.md#the-standalone-server-updates-itself) describes each step. What an operator needs to know:

- It installs only a strictly newer release whose `.sig` matches the updater public key built into the server.
- Before swapping, it writes `<GHOSTCHAT_DATABASE>.pre-update.bak` next to the database (replacing the one of the previous update); migrations of the new version still write their own `pre-<migration>.bak`. If `GHOSTCHAT_DATABASE` names a GhostChat database, the backup is of `muhabbet.sqlite`, the file the server actually uses.
- The previous exe is kept as `<exe>.old` in the exe's folder until the new server has started and Windows releases the file; the download is staged there as `<exe>.new` and `<exe>.new.sig`. The exe's folder must be writable by the account that runs the server.
- The old server starts the new one with the same arguments, environment and working directory and exits once the new one answers `GET /health` with its version. If it does not within two minutes, the old exe is restored and keeps serving. If the new server had already migrated the database, the old exe is not restored (it cannot open that database): the new exe stays, the old process exits with code 1, and going back means restoring both `<exe>.old` and `<GHOSTCHAT_DATABASE>.pre-update.bak`.
- Clients are disconnected for a few seconds during the swap and reconnect by themselves. The updater waits up to 30 minutes for active calls to finish. Any remaining calls end on restart.
- Set `GHOSTCHAT_AUTO_UPDATE=false` to turn it off, for example when a service manager restarts the server whenever it exits (the manager would start a second copy next to the one the updater started), or when you want to choose the moment of each upgrade.
- `GHOSTCHAT_UPDATE_CHANNEL` selects the release channel: `stable` (the default, also when unset or blank) or `beta`, the prereleases built from the `beta` branch. Any other value logs a warning and follows stable. Beta uses the same signature, backup and no-downgrade rules; since a beta build carries a plain version, a beta build of the version the server already runs is ignored, and it takes effect only once its version is higher. See [UPDATES.md](UPDATES.md#update-channels-stable-and-beta).
- 4.0.53 and older servers (including 4.0.52 and 4.0.53) have no self-updater: replace the exe by hand once with 4.0.54 or newer.

## Environment

`GHOSTCHAT_BIND` defaults to `0.0.0.0:38241`; use `127.0.0.1:38241` when the HTTPS reverse proxy runs on the same host (see step 4 above for the proxy rule). `GHOSTCHAT_DATABASE` defaults to `muhabbet.sqlite` in the process working directory; use an absolute path for deployment (a GhostChat database named here is left alone, see step 3). `GHOSTCHAT_ATTACHMENT_DIR` is where uploaded files are stored; the default is `muhabbet-uploads` next to the database. An explicit value is used as given. Keep the folder private and back it up with the database. GhostChat's `ghostchat-attachments` folder is never read or written; its files (`<uuid>.blob`) never match an upload name. `GHOSTCHAT_INVITE_CODE` is the optional sign-up code (above). `GHOSTCHAT_REDIS_URL` (or `GHOSTCHAT_REDIS_CLUSTER_URLS`, with `GHOSTCHAT_REDIS_NAMESPACE` and `GHOSTCHAT_REDIS_TIMEOUT_MS`) optionally adds a shared request limit for all routes except `/health`; `GHOSTCHAT_REQUIRE_REDIS=1` refuses requests while it is not configured. `GHOSTCHAT_AUTO_UPDATE=false` turns off the Windows server's self-update and `GHOSTCHAT_UPDATE_CHANNEL=beta` makes it follow the beta channel (see above). `GHOSTCHAT_EXPECT_VERSION` is set by the self-updater for the exe it starts; do not set it by hand. `RUST_LOG` configures server logging. Request bodies and logs do not include authentication tokens.

`GHOSTCHAT_STUN_URLS`, `GHOSTCHAT_TURN_URLS` and `GHOSTCHAT_TURN_SHARED_SECRET` are unused. The media server advertises its own endpoint directly. There is no LiveKit dependency.

See [server.env.example](../server.env.example) for placeholders. Do not place real secrets in that file.

## Operational limits

The server has health endpoint `GET /health` (it reports `status`, `service` and the server `version`; the self-updater depends on it), `GET /api/info` (name, version, whether an invite code is needed), SQLite WAL mode, versioned migrations, a five-second SQLite busy timeout, and graceful Ctrl+C shutdown. It does not include a TLS listener, clustered presence, replicated rate limits (with or without Redis, the sign-up, key-login, upload, action and WebSocket limits count in one process; Redis only shares the general request limit), scheduled backups (it only backs up before a migration and keeps the three newest of those), metrics, or an operations dashboard. Use one server process per database.

Run exactly one server process: online state, WebSocket connections and the in-process rate limits live in that process's memory. A reverse proxy must pass WebSocket upgrades on `/ws`. Restarting the server disconnects the clients for a moment; they reconnect by themselves.

### Known limitations

- A crash or power cut during an upload can leave a `<random>.upload.part` file in the upload folder. The upload sweep (at start-up and every hour) deletes such files once they are older than 1 hour.
- The same sweep deletes uploads older than 24 hours that no message attachment, avatar or group icon references, so a file whose message, group or account went away is deleted at the next sweep after that. A file uploaded but never used is deleted after 24 hours.
- The sign-up, key-login, upload (60 per hour per user) and action limits are per process and reset when the server restarts, with or without Redis. Redis only adds the general request limit (200 per second overall, 600 per minute per session or client address).
