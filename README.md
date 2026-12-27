# IngUn Downloader

โปรแกรมช่วยดาวน์โหลดไฟล์และวิดีโอสำหรับ Windows, macOS, Linux และ Android ทำงานได้เองและทำงานร่วมกับ IngUn Browser

| ระบบ | ต้องการ | ไฟล์ติดตั้ง |
|---|---|---|
| Windows | Windows 10 หรือ 11 แบบ 64 บิต | `IngUn-Downloader-Setup-x64.exe` หรือ `IngUn-Downloader-Portable-x64.exe` |
| macOS | macOS 12 ขึ้นไป ทั้ง Apple silicon และ Intel | `IngUn-Downloader-macOS-universal.dmg` |
| Linux | WebKitGTK 4.1 เช่น Ubuntu 22.04 หรือ Debian 12 ขึ้นไป แบบ 64 บิต | `IngUn-Downloader-Linux-x64.deb` หรือ `.tar.gz` |
| Android | Android 8 ขึ้นไป | `IngUn-Downloader-Android.apk` |

## ทำอะไรได้บ้าง

- แบ่งไฟล์เป็นหลายส่วนแล้วโหลดพร้อมกัน เมื่อส่วนหนึ่งเสร็จก่อนจะไปช่วยส่วนที่เหลือ
- หยุดชั่วคราวและโหลดต่อได้ แม้เน็ตหลุดหรือปิดโปรแกรมไปแล้ว ถ้าเซิร์ฟเวอร์รองรับ
- จัดคิว จำกัดความเร็ว และตั้งช่วงเวลาให้คิวทำงาน (ช่วงเวลามีเฉพาะบนคอมพิวเตอร์)
- หาวิดีโอที่ฝังในหน้าเว็บ เลือกความละเอียดหรือเอาเฉพาะเสียง รองรับ HLS และ DASH แล้วรวมภาพกับเสียงเป็นไฟล์ MP4 เดียว
- รับงานจาก IngUn Browser พร้อมคุกกี้ของเว็บนั้น จึงโหลดไฟล์ที่ต้องล็อกอินได้
- ถามก่อนดาวน์โหลดทุกครั้ง จนกว่าคุณจะเลือกในหน้าต่างของโปรแกรมเองว่าไม่ต้องถามอีก และเลิกอนุญาตได้ทุกเมื่อ
- ตั้งเป็นตัวดาวน์โหลดหลักของ IngUn Browser ได้
- อัปเดตในตัว โหลดรุ่นใหม่ให้เอง ตรวจความถูกต้อง แล้วถามก่อนติดตั้ง
- ถ้ามี IngUn Antivirus ในเครื่อง จะให้ตรวจไฟล์ที่โหลดเสร็จ (Windows และ macOS)
- ธีมสว่างและมืด ภาษาไทยและอังกฤษ

## ข้อจำกัด

- วิดีโอที่มีระบบป้องกันลิขสิทธิ์ (DRM) เช่น Netflix และการถ่ายทอดสด ดาวน์โหลดไม่ได้ โปรแกรมจะบอกเหตุผล
- เว็บที่ซ่อนที่อยู่ของวิดีโอ เช่น YouTube ดาวน์โหลดไม่ได้
- ทำงานร่วมกับ IngUn Browser เท่านั้น เบราว์เซอร์อื่นใช้วิธีคัดลอกลิงก์มาวาง
- คุกกี้เก็บไว้ในหน่วยความจำเท่านั้น ไฟล์ที่ต้องล็อกอินและโหลดค้างไว้จึงอาจต้องเปิดหน้าเว็บนั้นอีกครั้งหลังปิดโปรแกรม
- ตัวติดตั้งยังไม่ได้ลงลายเซ็นดิจิทัล Windows และ macOS จึงเตือนเมื่อเปิดครั้งแรก
- Android 15 ขึ้นไปให้แอพดาวน์โหลดเบื้องหลังได้วันละหกชั่วโมง หลังจากนั้นต้องเปิดแอพเพื่อโหลดต่อ

## Development

| Folder | |
|---|---|
| `core/` | Rust: transfers, videos, the queue and updates, without a window |
| `desktop/` | Rust: the window (wry and tao), the handover from the browser, installing updates, packages |
| `android/` | Java: the Android app, with `android/jni` between it and the core. `android/standin` plays the browser in tests |
| `ui/` | The interface of all of them |
| `docs/browser-contract.md` | How IngUn Browser and the app talk to each other |
| `website/` | The product website |

```sh
# Linux: apt install libwebkit2gtk-4.1-dev
cargo run
cargo test
cargo build -p ingun-core --example drive --features testing && python3 core/tests/core.py target/debug/examples/drive
cargo build -p ingun-downloader --features testing && python3 desktop/tests/app.py target/debug/ingun-downloader shots

# Android, with the SDK, the NDK and cargo-ndk
cargo ndk --platform 26 -t arm64-v8a -t armeabi-v7a -t x86_64 -o android/app/src/release/jniLibs build --release -p ingun-android
cd android && ./gradlew assembleRelease
```

### Releasing

1. Change the version in `Cargo.toml` and `package/release.json`, and write there what is new.
2. Push the tag, for example `v0.1.0`. The workflow tests and builds everything and publishes the release.
   Installed apps find it through its `update.json`.

The Android app needs the secrets `INGUN_KEYSTORE_DATA` (base64), `INGUN_KEYSTORE_PASSWORD` and `INGUN_KEY_ALIAS`. Use the
key of IngUn Browser: only then do the two apps trust each other with cookies. Without it the release has no Android app.
