# Muhabbet

A private chat app for Windows, with a server you can run yourself. Muhabbet is the new name of GhostChat from release **6.0.0**; the repository, the crates and the executables keep their old names so that installed apps and servers can update themselves.

The desktop app is built with Tauri 2 and talks to a Rust server (Axum and SQLite). Signing up takes one thing, a name; there is no password, email address or phone number. The interface is in Turkish.

## Features

- **No password.** Type a name and you are in. The server gives your app a session and a recovery key; the key opens the same account on another computer.
- **Friends and direct messages.** Friend requests by name, direct chats between friends.
- **Groups.** Up to 10 people, an owner, a name and an icon.
- **Messages.** Replies, reactions, pins, edit and delete, mentions, typing indicators and read positions.
- **Files.** Images, video and other files up to 100 MB each, stored on the server under unguessable links.
- **Presence.** Online, idle, do not disturb and invisible, plus a custom status.
- **Your own server.** Run `ghostchat-server-windows-x64.exe` on a PC or a VPS; it updates itself from signed releases.
- **Calls** (voice, camera, screen) return in phase 2 of the 6.0.0 work; see [docs/VOICE.md](docs/VOICE.md).

Everyone starts with empty accounts after the move from GhostChat. Old GhostChat data is not migrated; it stays on disk untouched.

## Install

1. Download `Muhabbet_<version>_x64_en-US.msi` from the [latest release](https://github.com/crsh6663r4234/getchat/releases/latest) and run it. An installed GhostChat is updated in place by the signed update.
2. You need Windows 10 or 11 (x64). The installer adds the Microsoft Edge WebView2 Runtime if it is missing.
3. Windows may show a SmartScreen prompt, because the installer is signed for updates but is not always Authenticode-signed. See [docs/RELEASE_SECURITY.md](docs/RELEASE_SECURITY.md).

The app checks for signed updates at startup and every six hours. You can also check from **Ayarlar → Güncellemeler**, where **Beta güncellemeleri** opts in to the beta channel ([docs/UPDATES.md](docs/UPDATES.md)).

With no server address saved, the app connects to the Muhabbet server at https://ghost-cassper.duckdns.org. The private server built into the app (reachable only from that PC) is used only when you choose **Bu bilgisayar** in **Ayarlar → Sunucu adresi**. To chat between computers, everyone uses the same server address.

## Run your own server (Windows)

1. Download `ghostchat-server-windows-x64.exe` and its `.sha256` file from the same release, and check the hash.
2. Put it in a folder that only your account can write to. Set the variables below if you need them, then start it.
3. Expose it over HTTPS with a reverse proxy that terminates TLS, or with a Cloudflare tunnel. Keep the raw port closed to the internet. The proxy must reach the server over a loopback or private address and must set `X-Forwarded-For`, because the sign-up and key-login limits count by client address ([docs/DEPLOYMENT.md](docs/DEPLOYMENT.md)).

| Variable | Purpose |
| --- | --- |
| `GHOSTCHAT_BIND` | Listen address, default `0.0.0.0:38241`. Use `127.0.0.1:38241` when the proxy runs on the same machine. |
| `GHOSTCHAT_DATABASE` | SQLite file, default `muhabbet.sqlite`. Use an absolute path. A GhostChat database named here is left untouched and `muhabbet.sqlite` in the same folder is used instead. |
| `GHOSTCHAT_ATTACHMENT_DIR` | Folder for uploaded files, default `muhabbet-uploads` next to the database. |
| `GHOSTCHAT_INVITE_CODE` | Optional code required to sign up. Unset means open sign-up. |
| `GHOSTCHAT_AUTO_UPDATE` | `false` turns off self-update. |
| `GHOSTCHAT_UPDATE_CHANNEL` | `stable` (default) or `beta`. |
| `GHOSTCHAT_REDIS_URL`, `GHOSTCHAT_REDIS_CLUSTER_URLS`, `GHOSTCHAT_REQUIRE_REDIS` | Optional shared request limit. |
| `RUST_LOG` | Log level. |

`GHOSTCHAT_STUN_URLS`, `GHOSTCHAT_TURN_URLS` and `GHOSTCHAT_TURN_SHARED_SECRET` are documented for calls and are not read until phase 2. [`server.env.example`](server.env.example) lists the variables with placeholder values. Never commit real secrets.

The server backs up its database before a schema migration and before each self-update. Run one server process per database. Full deployment notes: [docs/DEPLOYMENT.md](docs/DEPLOYMENT.md). The client/server contract is [docs/PROTOCOL.md](docs/PROTOCOL.md).

## Security and privacy

- **Chats are plaintext on the server.** There is no end-to-end encryption (GhostChat's experimental MLS encryption is gone). The server operator can read messages and files and sees who talks to whom, and when.
- **The recovery key** is stored on the server only as an Argon2id hash; the session token only as a SHA-256 hash. The desktop keeps both in Windows Credential Manager. If you lose both, you lose the account.
- **Upload links** are random and unguessable but need no sign-in: anyone who has a link can open the file.
- **GhostChat's saved sessions** in Windows Credential Manager are neither read nor deleted.

Read the full notes in [docs/SECURITY.md](docs/SECURITY.md). To report a vulnerability, use the process in [SECURITY.md](SECURITY.md); please do not open a public issue.

## Build from source

Requirements: Rust (MSVC toolchain), the Windows SDK and WebView2. Node.js is needed for the UI tests only. The desktop crate builds on Windows; on Linux it also needs the GTK and WebKit development packages.

```bash
cargo build --release -p ghostchat-server
cargo build --release -p ghostchat-desktop
```

The checks that must pass are listed in [CONTRIBUTING.md](CONTRIBUTING.md).

## Documentation

- [Deployment](docs/DEPLOYMENT.md), [updates](docs/UPDATES.md), [troubleshooting](docs/TROUBLESHOOTING.md)
- [Protocol](docs/PROTOCOL.md), [feature list](docs/FEATURES.md), [calls (phase 2)](docs/VOICE.md)
- [Security and privacy](docs/SECURITY.md), [release signing](docs/RELEASE_SECURITY.md), [performance](docs/PERFORMANCE.md)

## License

MIT. See [LICENSE](LICENSE).

## Türkçe özet

Muhabbet, GhostChat'in 6.0.0 sürümüyle gelen yeni adı: Windows için bir sohbet uygulaması ve Rust ile yazılmış, kendi bilgisayarınızda ya da sunucunuzda çalıştırabileceğiniz bir sunucu.

- **Kurulum:** [Sürüm sayfasından](https://github.com/crsh6663r4234/getchat/releases/latest) `.msi` dosyasını indirip çalıştırın. Kurulu GhostChat, imzalı güncellemeyle kendiliğinden Muhabbet'e geçer. Herkes yeniden kayıt olur; eski veriler silinmez ama taşınmaz.
- **Hesap:** Şifre, e-posta ya da telefon yok; yalnızca bir ad. Kurtarma anahtarı hesabı başka bilgisayarda açar (**Ayarlar → Hesabım → Başka bilgisayarda aç**).
- **Kendi sunucunuz:** `ghostchat-server-windows-x64.exe` dosyasını çalıştırın ve HTTPS ile açın; ters vekil sunucu `X-Forwarded-For` göndermeli. Sunucu imzalı sürümlerden kendini günceller; kapatmak için `GHOSTCHAT_AUTO_UPDATE=false`. `GHOSTCHAT_DATABASE` eski bir GhostChat veritabanını gösteriyorsa ona dokunulmaz, aynı klasördeki `muhabbet.sqlite` kullanılır.
- **Şifreleme:** Uçtan uca şifreleme yok; sohbetler sunucuda düz metin olarak durur.
- **Aramalar:** Sesli, görüntülü arama ve ekran paylaşımı sonraki aşamada geri gelecek.
- **Güvenlik açığı:** Lütfen herkese açık bir konu açmayın; [SECURITY.md](SECURITY.md) dosyasındaki yolu kullanın.
