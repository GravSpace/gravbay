# Kontribusi ke gravbay

Terima kasih sudah berkontribusi.

## Standar kode

- Jalankan `cargo fmt --all -- --check` dan `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`.
- Jalankan `cargo test --workspace --locked`.
- Hindari `.unwrap()` / `.expect()` di kode produksi.
- Jangan menyimpan kredensial di log, config, atau commit.
- Jaga ukuran file kode ≤ 300 baris (batas keras 500 baris), fungsi ≤ 50 baris, dan komponen UI ≤ 250 baris.
- Dokumentasikan item publik di library crates (`gravbay-core`, `gravbay-protocols`, `gravbay-transfer`).
- Jangan menambahkan telemetri atau analytics.

## Lisensi

Dengan mengirim Pull Request, Anda menyetujui bahwa kontribusi Anda dilisensikan di bawah **Apache-2.0**.
