# DESIGN.md – Gravbay

Panduan identitas visual, logo, dan desain UI untuk Gravbay.

**Repo:** GitHub (`github.com/[org]/gravbay`)
**Lisensi:** Apache-2.0

## 1. Referensi: rustyfiles

Gravbay mengambil arah desain dari rustyfiles, file manager berbasis Rust + GPUI. Yang diambil adalah prinsipnya, bukan logo atau aset visualnya:

- **Kecepatan sebagai identitas.** Angka benchmark ditampilkan jelas di README dan website.
- **Tampilan native.** Mica di Windows, material/vibrancy di macOS, dan mengikuti tema sistem.
- **UI tenang dan padat.** Tabs, breadcrumb, sidebar pinned, dan details view sebagai tampilan utama.
- **Keyboard-first.** Command palette dan semua shortcut bisa diubah.
- **Jujur dan privat.** "No account, no ads, nothing sent anywhere."
- **Nama huruf kecil.** Ditulis `gravbay` di logo dan UI.

## 2. Konsep merek

**Nama:** gravbay = _gravity_ + _bay_. Bay adalah dermaga tempat muatan keluar-masuk. Gravity berarti file "jatuh" dengan mulus ke tujuan.

**Tagline:** "Files land where they belong."
**Alternatif (ID):** "File mendarat di tempatnya."

**Kepribadian:** cepat, tenang, dapat dipercaya, teknis tapi ramah.

**Tone tulisan:**

- Kalimat pendek dan langsung
- Angka konkret, bukan klaim kosong ("listing 10.000 file dalam 0,1 detik", bukan "super cepat")
- Pesan error menjelaskan masalah dan langkah berikutnya

## 3. Logo

### Konsep

Sebuah lengkung "bay" (bentuk U/dermaga) dengan satu titik yang turun ke dalamnya, seperti file yang jatuh tepat ke tempatnya karena gravitasi.

- **Simbol:** lengkung U tebal dengan ujung membulat, dan titik bulat di atas tengahnya. Titik sedikit terpotong oleh garis lintasan tipis untuk memberi kesan gerak.
- **Wordmark:** `gravbay` huruf kecil, geometric sans, weight 600, letter-spacing −1%.
- **Lockup:** simbol di kiri dan wordmark di kanan, dengan jarak = lebar titik × 1,5.

### Varian

- Simbol saja (ikon aplikasi, favicon)
- Horizontal (simbol + wordmark) untuk header README dan website
- Monokrom hitam dan putih

### Ikon aplikasi

- macOS: squircle sesuai template macOS, gradient biru tua ke biru
- Windows: tanpa container, simbol penuh dengan bayangan halus (gaya Fluent)
- Linux: versi SVG simbolik untuk tema monokrom
- Ukuran wajib: 16, 24, 32, 48, 64, 128, 256, 512, 1024 px

### Aturan

- Area kosong minimal = tinggi titik di semua sisi
- Ukuran minimum simbol: 16 px; wordmark: 64 px lebar
- Jangan diputar, diberi outline, diregangkan, atau diganti warnanya di luar palet

## 4. Warna

### Brand

| Nama         | Hex       | Pemakaian                          |
| ------------ | --------- | ---------------------------------- |
| Bay Blue     | `#2F6BFF` | Warna utama, aksi utama, fokus     |
| Deep Harbor  | `#0E1A33` | Logo gelap, latar gelap brand      |
| Signal Amber | `#FFB020` | Aksen, progres transfer, highlight |
| Mist         | `#EEF2FA` | Latar terang brand                 |

### Status

| Nama       | Hex       |
| ---------- | --------- |
| Sukses     | `#22A06B` |
| Peringatan | `#E2A400` |
| Error      | `#E5484D` |
| Info       | `#2F6BFF` |

### Tema UI

| Token            | Terang                         | Gelap                          |
| ---------------- | ------------------------------ | ------------------------------ |
| `bg.window`      | `#F7F8FA` (atau Mica/vibrancy) | `#16181D` (atau Mica/vibrancy) |
| `bg.surface`     | `#FFFFFF`                      | `#1E2128`                      |
| `bg.hover`       | `#EEF1F6`                      | `#262A33`                      |
| `bg.selected`    | `#2F6BFF1F`                    | `#2F6BFF33`                    |
| `text.primary`   | `#14171F`                      | `#E8EAF0`                      |
| `text.secondary` | `#5B6272`                      | `#9AA1B2`                      |
| `border`         | `#E3E6EC`                      | `#2C3039`                      |
| `accent`         | `#2F6BFF`                      | `#5B8CFF`                      |

Semua kombinasi teks dan latar wajib lolos kontras WCAG AA (4.5:1).

## 5. Tipografi

- **UI:** font sistem (SF Pro di macOS, Segoe UI Variable di Windows, Inter di Linux)
- **Wordmark & website:** Inter atau Geist, weight 600
- **Monospace (path, log, permission):** JetBrains Mono atau font mono sistem

| Gaya               | Ukuran | Weight |
| ------------------ | ------ | ------ |
| Judul panel        | 15 px  | 600    |
| Body / list        | 13 px  | 400    |
| Caption / metadata | 12 px  | 400    |
| Mono               | 12 px  | 400    |

## 6. Layout UI

```
┌───────────────────────────────────────────────────────────┐
│ [tab: prod-server] [tab: s3-assets] [+]          ⌘K       │
├──────────────┬────────────────────────────────────────────┤
│ Bookmarks    │ ◀ ▶  / var / www / html          🔍 filter  │
│  ★ prod      ├────────────────────────────────────────────┤
│  ★ staging   │ Nama          Ukuran   Diubah     Perm      │
│ Cloud        │ 📁 assets      —       2 jam lalu drwxr-xr-x│
│  ☁ s3-assets │ 📄 index.html  4,2 KB  kemarin    -rw-r--r--│
│              │ ...                                         │
├──────────────┴────────────────────────────────────────────┤
│ Transfer: 3 aktif · 12,4 MB/s · ETA 0:42      [▲ panel]   │
└───────────────────────────────────────────────────────────┘
```

- **Tabs** di atas, satu tab per koneksi; bisa di-drag dan ditarik keluar jadi window baru
- **Sidebar** kiri: bookmark, grup, dan cloud
- **Breadcrumb** yang bisa diklik dan diedit sebagai teks
- **Details view** sebagai default; icon view opsional
- **Status bar** transfer di bawah, bisa dibuka jadi panel antrean
- **Dual pane (P1):** lokal di kiri dan remote di kanan

## 7. Komponen

- **Tombol:** tinggi 28 px, radius 6 px; primary memakai `accent`
- **Input:** tinggi 28 px, radius 6 px, ring fokus 2 px `accent`
- **Baris list:** tinggi 24 px (padat) atau 28 px (nyaman)
- **Progress bar:** tinggi 4 px, warna Signal Amber, berubah hijau saat selesai dan merah saat gagal
- **Toast:** pojok kanan bawah, hilang otomatis setelah 4 detik kecuali error
- **Dialog konfirmasi:** aksi berbahaya (hapus, timpa) memakai warna error dan tidak jadi tombol default
- **Command palette:** `Ctrl/⌘ + Shift + P`, pencarian fuzzy untuk semua aksi
- **Ikon:** Lucide (line, stroke 1,5 px, ukuran 16 px)

## 8. Spacing, radius, dan gerak

- **Grid:** kelipatan 4 px (4, 8, 12, 16, 24, 32)
- **Radius:** 4 px (kecil), 6 px (default), 10 px (panel/dialog)
- **Animasi:** 120–180 ms, ease-out; tanpa animasi saat "Reduce motion" aktif
- Animasi tidak boleh menahan input pengguna

## 9. Material per platform

- **Windows 11:** Mica untuk window, Acrylic untuk menu dan popover
- **macOS:** vibrancy untuk sidebar dan titlebar
- **Linux:** warna solid dari token tema
- Fallback ke warna solid saat GPU sibuk atau efek transparansi dimatikan

## 10. Prinsip UX

1. **Tidak pernah freeze.** Semua I/O di background; UI selalu merespons.
2. **Status selalu terlihat.** Koneksi, transfer, dan error selalu tampil di status bar.
3. **Keyboard dulu.** Setiap aksi punya shortcut dan ada di command palette.
4. **Aman secara default.** Konfirmasi untuk hapus dan timpa; peringatan jelas jika host key berubah.
5. **Privat.** Tanpa akun, tanpa iklan, tanpa telemetri.

## 11. Aset GitHub

- `assets/logo/`: SVG dan PNG untuk semua varian logo
- `assets/icons/`: ikon aplikasi per platform (`.icns`, `.ico`, PNG)
- `assets/social/`: social preview 1280 × 640 px (logo + tagline di latar Deep Harbor)
- README dimulai dengan logo horizontal, tagline, tabel benchmark, lalu tombol download per OS
- Badge: versi terbaru, lisensi Apache-2.0, status CI, dan platform

## 12. Yang tidak boleh

- Menyalin logo, ikon, ilustrasi, atau screenshot rustyfiles
- Memakai warna di luar palet untuk elemen UI utama
- Menampilkan klaim kecepatan tanpa angka benchmark dan cara pengukurannya
