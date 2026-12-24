# PRD: Gravbay – Aplikasi File Transfer Desktop

**Status:** Draft
**Tanggal:** 23 Desember 2026
**Pemilik:** [Nama]
**Lisensi:** Apache-2.0 (open-source)

## 1. Ringkasan

Gravbay adalah aplikasi desktop native untuk browse, upload, download, dan mengelola file di server remote dan cloud storage. Gravbay dibangun dengan Rust dan GPUI supaya cepat, ringan, dan responsif, termasuk saat membuka folder berisi ribuan file. Gravbay tersedia untuk macOS, Linux, dan Windows sejak v1.

## 2. Latar belakang dan masalah

- Banyak aplikasi file transfer terasa lambat, berat, atau tampilannya tidak native.
- Pengguna sering memakai beberapa aplikasi berbeda untuk SFTP, FTP, dan S3.
- Transfer file besar sering gagal tanpa resume yang andal.
- Mengedit file di server lewat SSH/vim tidak nyaman bagi banyak orang.

## 3. Tujuan

- Satu aplikasi untuk SFTP, FTP/FTPS, WebDAV, dan S3.
- Startup di bawah 1 detik dan UI tetap 60 fps saat transfer berjalan.
- Transfer yang andal: resume, retry otomatis, dan antrean yang jelas.
- Kredensial tersimpan aman di keychain OS.
- Privasi penuh: tanpa telemetri.

### Bukan tujuan (untuk v1)

- Aplikasi mobile atau web
- Mount drive di Finder/Explorer
- Kolaborasi atau sharing antar pengguna
- Sinkronisasi real-time di background
- Telemetri atau analytics dalam bentuk apa pun

## 4. Target pengguna

- **Web developer:** deploy dan edit file di server lewat SFTP/FTP.
- **DevOps/engineer:** mengelola bucket S3 dan server.
- **Desainer/content creator:** upload aset besar ke cloud atau server klien.

## 5. User stories

1. Sebagai developer, saya ingin menyimpan bookmark server supaya bisa terhubung dengan satu klik.
2. Sebagai developer, saya ingin login dengan SSH key atau ssh-agent supaya tidak perlu mengetik password.
3. Sebagai pengguna, saya ingin drag & drop file dari Finder/Explorer/file manager Linux untuk upload.
4. Sebagai pengguna, saya ingin melihat progres, kecepatan, dan ETA setiap transfer.
5. Sebagai pengguna, saya ingin transfer yang terputus bisa dilanjutkan, tidak mulai dari awal.
6. Sebagai developer, saya ingin membuka file remote di editor lokal dan otomatis ter-upload saat disimpan.
7. Sebagai engineer, saya ingin membuka beberapa koneksi di tab berbeda.
8. Sebagai pengguna, saya ingin diperingatkan jika host key atau sertifikat server berubah.

## 6. Kebutuhan fungsional

### 6.1 Connection manager (P0)

- Buat, edit, hapus, duplikasi, dan kelompokkan bookmark
- Autentikasi: password, SSH key (dengan passphrase), ssh-agent (termasuk Pageant/OpenSSH agent di Windows), access key S3
- Tombol uji koneksi
- Import dari `~/.ssh/config`

### 6.2 File browser (P0)

- Tampilan list: nama, ukuran, tanggal ubah, permission, owner
- Sort per kolom, breadcrumb, back/forward, refresh
- Toggle file tersembunyi
- Filter nama file di folder aktif
- Virtualized list untuk 10.000+ file

### 6.3 Operasi file (P0)

- Upload, download, rename, hapus (dengan konfirmasi), folder baru
- Edit permission (chmod)
- Drag & drop dari dan ke OS
- Copy path remote

### 6.4 Antrean transfer (P0)

- Konkurensi bisa diatur (default 3)
- Progres per file dan total, kecepatan, ETA
- Pause, resume, cancel, retry
- Resume transfer parsial
- Retry otomatis dengan backoff
- Aturan bentrok file: timpa, lewati, ganti nama, tanya

### 6.5 Edit file remote (P1)

- Buka di editor default atau editor pilihan
- Pantau perubahan file lokal lalu upload otomatis
- Notifikasi jika upload gagal

### 6.6 Multi-tab (P1)

- Beberapa koneksi aktif sekaligus, masing-masing di tab sendiri

### 6.7 Setelah v1 (P2)

- Sinkronisasi folder dengan preview perubahan
- Google Drive, Dropbox, OneDrive (OAuth)
- Enkripsi sisi klien
- Preview file dan pencarian di folder remote

## 7. Kebutuhan non-fungsional

- **Performa:** startup < 1 detik; listing 10.000 file < 2 detik setelah data diterima; UI tidak pernah freeze.
- **Keamanan:** kredensial hanya di keychain OS (Keychain, Secret Service, Windows Credential Manager); tidak ada kredensial di log atau config; verifikasi known_hosts dan TLS.
- **Privasi:** tidak ada telemetri, analytics, atau koneksi ke server Gravbay. Crash log hanya disimpan lokal.
- **Keandalan:** transfer 10 GB bisa dilanjutkan setelah koneksi putus.
- **Platform:** macOS, Linux, dan Windows dirilis bersamaan di v1.
- **Aksesibilitas:** navigasi penuh dengan keyboard; tema terang dan gelap.

## 8. Arsitektur teknis

| Lapisan    | Teknologi                                               |
| ---------- | ------------------------------------------------------- |
| Bahasa     | Rust stable, edition 2021                               |
| UI         | GPUI (dikunci ke commit Zed tertentu), `gpui-component` |
| Async      | Executor GPUI untuk UI, `tokio` untuk I/O               |
| SFTP       | `russh` + `russh-sftp`                                  |
| FTP/FTPS   | `suppaftp`                                              |
| WebDAV     | `reqwest` + `quick-xml`                                 |
| S3         | `aws-sdk-s3` atau `object_store`                        |
| Kredensial | `keyring`                                               |
| Config     | `serde` + TOML, `directories`                           |
| File watch | `notify`                                                |
| Logging    | `tracing` (lokal saja)                                  |

**Struktur workspace Cargo:**

- `gravbay-core`: trait `RemoteFs`, tipe `RemoteEntry`/`RemotePath`, error terpadu
- `gravbay-protocols`: implementasi per protokol di balik feature flag
- `gravbay-transfer`: antrean, konkurensi, resume, retry
- `gravbay-app`: UI GPUI, state, actions, dan keybindings

## 9. Metrik keberhasilan

Karena tanpa telemetri, metrik diukur dari test dan komunitas:

- Tingkat keberhasilan transfer ≥ 99% di test suite integrasi
- Waktu dari buka aplikasi ke terhubung < 5 detik (dengan bookmark), diukur di benchmark
- Startup < 1 detik di ketiga OS, diukur di CI
- Jumlah download rilis, GitHub stars, dan issue bug kritis per rilis

## 10. Rencana rilis

| Milestone     | Isi                                           | Estimasi |
| ------------- | --------------------------------------------- | -------- |
| M1 – Fondasi  | `core`, SFTP, kerangka UI GPUI di 3 OS        | 4 minggu |
| M2 – Browser  | File browser, operasi file, bookmark          | 3 minggu |
| M3 – Transfer | Antrean, resume, drag & drop di 3 OS          | 4 minggu |
| M4 – Protokol | FTP/FTPS, WebDAV, S3                          | 3 minggu |
| M5 – Polish   | Edit remote, multi-tab, tema, installer, beta | 3 minggu |

**Distribusi v1:** `.dmg` (macOS, signed + notarized), `.msi`/`.exe` (Windows, signed), AppImage/`.deb`/Flatpak (Linux).

## 11. Risiko

- **API GPUI belum stabil:** kunci versi ke commit tertentu dan bungkus komponen UI di lapisan sendiri.
- **Dukungan Windows di GPUI lebih baru:** prototipe di Windows sejak M1 dan alokasikan waktu ekstra untuk bug rendering, DPI scaling, dan font.
- **Dokumentasi GPUI minim:** jadikan kode Zed sebagai referensi.
- **Perbedaan perilaku server FTP:** siapkan test di beberapa server via Docker.
- **Drag & drop dan path lintas OS:** prototipe sejak M1; uji path Windows (backslash, drive letter, path panjang).
- **Code signing:** siapkan sertifikat Apple Developer dan Windows sejak awal.

## 12. Testing

- Unit test untuk `core` dan `transfer`
- Integration test dengan server Docker: OpenSSH, vsftpd, MinIO, WebDAV
- `clippy` tanpa warning, `rustfmt`
- CI GitHub Actions untuk macOS, Linux, dan Windows

## 13. Open-source

- Lisensi Apache-2.0 dengan file `LICENSE` dan `NOTICE`
- Cek kompatibilitas lisensi semua dependency dengan `cargo-deny`
- Sediakan `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, dan template issue/PR
