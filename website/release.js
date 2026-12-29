// Single place for release facts. This is the only file to edit when a release is ready.
// published: false hides every download link and the page says the app is in development.
// An empty url marks that platform as coming later. "more" lists other files for the same system: [Thai label, English label, url, size].
// Set published to true once the files are on the GitHub release, and check each size against the released file.
// browser: the version of IngUn Browser that hands downloads over. Leave it empty until that version is released.
{
const files = "https://github.com/erkawit/ingun-downloader/releases/latest/download/IngUn-Downloader-";
window.RELEASE = {
  published: true,
  repo: "https://github.com/erkawit/ingun-downloader",
  version: "0.1.2",
  browser: "0.9.0",
  windows: { url: files + "Setup-x64.exe", size: "3.8 MB", requires: "Windows 10 (1809) / 11, 64-bit", more: [["รุ่นพกพา ไม่ต้องติดตั้ง", "Portable, no installation", files + "Portable-x64.exe", "4.4 MB"]] },
  mac: { url: files + "macOS-universal.dmg", size: "4.8 MB", requires: "macOS 12+, Apple silicon / Intel", more: [] },
  linux: { url: files + "Linux-x64.deb", size: "1.8 MB", requires: "Ubuntu 22.04+ / Debian 12+, x64", more: [["ไฟล์ .tar.gz สำหรับระบบอื่นที่มี WebKitGTK 4.1", ".tar.gz for others with WebKitGTK 4.1", files + "Linux-x64.tar.gz", "2.4 MB"]] },
  android: { url: files + "Android.apk", size: "9.1 MB", requires: "Android 8+", more: [] }
};
}
