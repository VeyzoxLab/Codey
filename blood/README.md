# Bộ máy WASM bằng Blood

`public/priority.wasm` được biên dịch từ `lib.blood` và chạy cục bộ hoàn toàn (0 import từ môi trường bên ngoài). Trình duyệt tắt WebAssembly sẽ tự dùng các hàm JS tương đương trong `public/priority.js`.

Ba hàm được xuất trong `public/priority.wasm`:

1. `rank_task(priority, days, done)` — Xếp hạng Todo theo nhóm quá hạn / hôm nay / 7 ngày tới / còn lại / chưa có hạn (`-1` nếu đã xong).
2. `score_match(query_len, text_len, exact, prefix, boundary, pos)` — Chấm điểm khớp mờ cho Command Palette (`Ctrl+K`) và autocomplete `@file`.
3. `context_health(used_bytes, max_bytes, msg_count, max_msgs)` — Tính phần trăm sử dụng ngữ cảnh (`0..=100`), chia KiB trước khi nhân để tránh tràn số 32-bit.

## Biên dịch lại trên Windows x64

```powershell
# Blood yêu cầu thư mục cache nằm ngoài checkout.
$env:BLOOD_CACHE_DIR = Join-Path $env:TEMP 'codey-blood-cache'
$env:BLOOD_CC="$pwd\.tools\wasi\bin\clang.exe"
$env:BLOOD_WASM_LD="$pwd\.tools\wasi\bin\wasm-ld.exe"
Push-Location blood
../.tools/blood/bin/blood.exe check
../.tools/blood/bin/blood.exe test --engine vm
../.tools/blood/bin/blood.exe build priority.rank_task -o ../public/priority.wasm --target wasm32-unknown-unknown --emit cdylib --opt z
Pop-Location
node --test blood/test.mjs
```
