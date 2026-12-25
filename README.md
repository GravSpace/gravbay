<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/gravbay-horizontal-white.svg" />
    <img src="assets/logo/gravbay-horizontal.svg" alt="gravbay" width="240" />
  </picture>
</p>

<p align="center">Files land where they belong.</p>

<p align="center">
  <img alt="Version" src="https://img.shields.io/badge/version-0.1.0--beta.2-2F6BFF" />
  <img alt="License" src="https://img.shields.io/badge/license-Apache--2.0-22A06B" />
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-0E1A33" />
</p>

Native cross-platform desktop file transfer client written in Rust and GPUI. Zero account, zero ads, zero telemetry. Credentials live exclusively in the OS keychain (macOS Keychain, Linux Secret Service, Windows Credential Manager).

## Status beta

`0.1.0-beta.2` completes milestones M1–M5:

- **Protocols:** SFTP (`russh` + `russh-sftp`), FTP/FTPS (`suppaftp` + `rustls`), WebDAV (`reqwest` + `quick-xml`), and S3 / S3-compatible storage (`aws-sdk-s3` for AWS, MinIO, R2, Wasabi).
- **Multi-tab browser:** independent connection tabs with virtualized list (`uniform_list`), sort by column, breadcrumb navigation, back/forward history, filter, hidden-file toggle, and compact (24 px) / comfortable (28 px) row density.
- **Transfer queue:** default 3 concurrent slots, pause/resume/cancel/retry with backoff, partial transfer resume, Signal Amber 4 px progress bars, conflict resolution modal (overwrite, skip, rename, apply-to-all), and OS drag-in uploads.
- **Remote edit:** open selected remote files in the OS default editor, watch saves with `notify` (400 ms debounce + SHA-256 diff), and auto-re-upload on save with toast notifications.
- **Security:** explicit TOFU modal with SHA-256 fingerprint verification for SSH host keys and TLS certificates; connection blocked on mismatch until approved; zero plaintext secrets in TOML config or logs.
- **Theme & motion:** light, dark, and system appearance tracking, persisted row density, and persisted `reduce_motion` toggle.

Installer binaries from beta releases are currently **unsigned** (Apple Developer ID and Windows Authenticode certificates are not yet configured). Recursive folder downloads, tab drag-out to separate windows, and a custom editor picker are deferred past beta.

## Pintasan keyboard

| Aksi | macOS | Linux / Windows |
| --- | --- | --- |
| Command palette | `⌘⇧P` / `⌘K` | `Ctrl+Shift+P` / `Ctrl+K` |
| Bookmark baru | `⌘N` | `Ctrl+N` |
| Tab baru / tutup tab | `⌘T` / `⌘W` | `Ctrl+T` / `Ctrl+W` |
| Edit file terpilih | `⌘E` | `Ctrl+E` |
| Folder baru | `⌘⇧N` | `Ctrl+Shift+N` |
| Refresh folder | `⌘R` | `Ctrl+R` |
| Toggle file tersembunyi | `⌘⇧H` | `Ctrl+Shift+H` |
| Copy path remote | `⌘⇧C` | `Ctrl+Shift+C` |
| Back / Forward | `⌘[` / `⌘]` | `Ctrl+[` / `Ctrl+]` |
| Panel antrean transfer | `⌘J` | `Ctrl+J` |

## Struktur workspace

| Crate | Peran |
| --- | --- |
| `gravbay-core` | Trait `RemoteFs`, `RemotePath`, `RemoteEntry`, bookmark, config (`theme`, `row_density`, `reduce_motion`), `known_hosts`, parser `~/.ssh/config` |
| `gravbay-protocols` | Backend `sftp`, `ftp`, `webdav`, dan `s3` di balik feature flag independen |
| `gravbay-transfer` | Antrean konkuren, aturan bentrok, backoff retry, persistensi TOML tanpa secret |
| `gravbay-app` | UI desktop GPUI (`gpui-kit`), multi-tab, remote edit (`notify`), dan jembatan `tokio` |

## Build & pengujian

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features
cargo run -p gravbay-app
```

Test integrasi Docker (`vsftpd` & `minio`, memerlukan Docker dan download image lokal):

```bash
docker compose -f docker/docker-compose.yml --profile m4 up -d
cargo test -p gravbay-protocols --test docker_protocols -- --ignored
```

Packaging beta:

```bash
./scripts/package-macos.sh   # macOS .app + .dmg (default: versi di Cargo.toml)
./scripts/package-linux.sh   # Linux AppDir / AppImage (default: versi di Cargo.toml)
```

Workflow rilis lintas platform (macOS `.dmg`, Linux `.AppImage`, Windows `.zip`) tersedia di `.github/workflows/release.yml`.

## Benchmark

Pengukuran startup, listing 10.000 file, dan resume transfer 10 GB belum dijalankan pada perangkat referensi standar. Angka benchmark akan dipublikasikan setelah harness otomatis dan spesifikasi mesin uji didokumentasikan sesuai prinsip `DESIGN.md` §12.

## Lisensi

Apache License 2.0 — lihat [LICENSE](LICENSE) dan [NOTICE](NOTICE).
