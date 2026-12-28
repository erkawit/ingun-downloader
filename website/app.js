{
const $ = id => document.getElementById(id), all = q => document.querySelectorAll(q), root = document.documentElement, R = window.RELEASE;
const EN = {
  skip:"Skip to content", n1:"Splitting files", n2:"Video in pages", n3:"Permission", n4:"Features", n5:"Download",
  h1:"Download big files, pause, and pick up where you left off", h2:"IngUn Downloader is an app for downloading files and the video embedded in web pages, on Windows, Mac, Linux and Android.",
  cta:"Go to downloads", cap:"The app on a computer and on Android, with sample files",
  s1:"Split a file into parts and download them together", s2:"Some servers limit the speed of each connection. Opening several at once makes fuller use of your internet.",
  s3:"If the server has no such limit, splitting makes nothing faster, and no app can download faster than the internet you have. The app can use up to 32 parts per file. Try it in this example.",
  s4:"Server", s5:"Limits each connection to 20 Mbps", s6:"No limit", s7:"Connections", s9:"Your internet, 100 Mbps", s8:"Calculated for a 1 GB file on a 100 Mbps line. Not a measurement of the app.",
  v1:"Found a video in a page? Choose to keep it", v2:"Paste the link of a web page and the app looks for the videos in it. Pick a resolution, or only the sound. When picture and sound come separately, they are joined into one MP4 file.",
  v3:"It cannot download video protected with DRM, live broadcasts, or video from sites that hide its address, such as YouTube. Only download video you have the right to keep.",
  c1:"It asks you before every download", c2:"See the file name, size and folder before you agree. Downloads from IngUn Browser are asked about too, until you choose not to be asked again, and you can take that back at any time.", c4:"Meet IngUn Browser",
  f1:"What else it does", f2:"Menus in Thai and English, with light and dark themes",
  f3:"Any file type", f4:"Documents, music, video, archives or installers", f5:"Pause and resume", f6:"Continues from the same point even after the connection drops or the app closes, if the server supports it",
  f7:"Queue and speed", f8:"Line up files, limit the speed, and on a computer set the hours when the queue runs", f9:"Sorted by kind", f10:"See only videos, music or documents. On a computer it can also sort them into folders.",
  f11:"Virus check after download", f12:"If IngUn Antivirus is installed, it checks finished files on Windows and Mac", f13:"Updates inside the app", f14:"Fetches new versions and asks before installing, with no need to come back to this site",
  d1:"The first version is in development", d2:"It is not open for download yet. When it is ready, the link for each system will be here.", d3:"Follow progress on GitHub",
  o0:"If your device warns you the first time", o1:"The warning appears because the installers do not have a publisher certificate from Microsoft or Apple yet, and the app is not in Google Play. Only open files you downloaded from this page.",
  o2:"Open the installer. If a blue window says Windows protected your PC, press More info", o3:"Check that the file name is IngUn-Downloader-Setup-x64.exe, then press Run anyway",
  o4:"Open the app once. When your Mac says it cannot be opened, press Done", o5:"Open System Settings, choose Privacy & Security and scroll down to Security", o6:"Press Open Anyway and enter your Mac password",
  o7:"On Ubuntu or Debian, open a terminal in your download folder and run this command", o8:"Open the APK file you downloaded", o9:"If your device asks, allow the browser or file app you used to install apps, then press Install",
  dn:"One coffee buys this project a little more time...", db:"Donate with Buy Me a Coffee", src:"Source code on GitHub", top:"Back to top"
};
const TH = {}; for (const e of all("[data-i]")) TH[e.dataset.i] = e.textContent;
const save = (k, v) => { try { localStorage[k] = v; } catch {} };
let lang = "th"; try { if (localStorage.lang === "en") lang = "en"; } catch {}
const T = (th, en) => lang === "en" ? en : th;
const icon = n => `<svg class="i" aria-hidden="true"><use href="#i-${n}"/></svg>`;

// Splitting: total speed is the smaller of the line and connections x per-connection limit.
const LINE = 100, FILE = 8000; // Mbps, megabits
let cap = 20, conn = 4;
function drawSpeed() {
  const total = Math.min(LINE, cap * conn), t = Math.round(FILE / total), m = Math.floor(t / 60), s = t % 60;
  for (const b of $("limit").children) b.setAttribute("aria-pressed", +b.dataset.v === cap);
  for (const b of $("conn").children) b.setAttribute("aria-pressed", +b.dataset.v === conn);
  $("pipe").innerHTML = Array(conn).fill(`<i style="width:${total / conn / LINE * 100}%"></i>`).join("");
  $("res").textContent = T(`รวม ${total} Mbps ใช้เวลา ${m} นาที${s ? ` ${s} วินาที` : ""}`, `${total} Mbps in total, ${m} min${s ? ` ${s} s` : ""}`);
}
$("limit").addEventListener("click", e => { const b = e.target.closest("button"); if (b) { cap = +b.dataset.v; drawSpeed(); } });
$("conn").addEventListener("click", e => { const b = e.target.closest("button"); if (b) { conn = +b.dataset.v; drawSpeed(); } });

// Downloads, from release.js
function drawGet() {
  const P = [["Windows", R.windows], ["Mac", R.mac], ["Linux", R.linux], ["Android", R.android]], open = p => R.published && p.url, ready = P.some(([, p]) => open(p));
  $("get").innerHTML = P.map(([n, p]) => `<div><h3>${n}</h3>${open(p)
    ? `<p>${[p.requires, p.size].filter(Boolean).join(", ")}</p><a class="btn" href="${p.url}">${T("ดาวน์โหลด", "Download")} ${R.version}</a>${p.more.map(([th, en, u, size]) => `<p><a href="${u}">${T(th, en)} (${size})</a></p>`).join("")}`
    : `<p class="st">${ready ? T("เปิดให้ดาวน์โหลดภายหลัง", "Coming later") : T("กำลังพัฒนา", "In development")}</p>`}</div>`).join("");
  $("notes").href = R.repo;
  $("first-open").hidden = !ready;
  if (!ready) return;
  $("herodl").innerHTML = P.filter(([, p]) => open(p)).map(([n, p]) => `<a class="btn" href="${p.url}">${icon("down")}${T("ดาวน์โหลดสำหรับ", "Download for")} ${n}</a>`).join("");
  $("dh").textContent = T("ดาวน์โหลด IngUn Downloader", "Download IngUn Downloader");
  $("dp").textContent = T(`รุ่น ${R.version} เปิดให้ดาวน์โหลดแล้ว`, `Version ${R.version} is ready to download.`);
  $("notes").href = R.repo + "/releases/tag/v" + R.version; $("notes").textContent = T("ดูรายละเอียดรุ่นและค่า SHA-256 บน GitHub", "See release notes and SHA-256 values on GitHub");
}

// Screenshots exist for both languages and both themes: img/app/<name>-<language>-<theme>.webp
function drawShots() { for (const i of all("[data-shot]")) i.src = `img/app/${i.dataset.shot}-${lang}-${i.classList.contains("dk") ? "dark" : "light"}.webp`; }

// What works with IngUn Browser depends on the browser version that is out.
function drawPair() {
  $("pair").textContent = R.browser
    ? T(`ตั้งแต่ IngUn Browser รุ่น ${R.browser} เบราว์เซอร์จะถามก่อนว่าให้แอพนี้ดาวน์โหลดแทนทุกครั้ง เฉพาะเมื่อคุณเลือก หรือไม่ใช้ และส่งวิดีโอที่พบในหน้าเว็บมาให้ได้ ถ้าใช้เบราว์เซอร์อื่น ให้คัดลอกลิงก์มาวาง`, `From version ${R.browser}, IngUn Browser asks whether this app should take over downloads always, only when you choose it, or never. It can also hand over videos it finds in a page. With other browsers, copy the link and paste it.`)
    : T("IngUn Browser รุ่นที่ส่งงานมาให้แอพนี้ได้ยังไม่เปิดให้ดาวน์โหลด ระหว่างนี้คัดลอกลิงก์จากเบราว์เซอร์ใดก็ได้มาวาง", "The IngUn Browser version that can hand downloads to this app is not out yet. Until then, copy a link from any browser and paste it.");
}

function draw() {
  root.lang = lang;
  for (const e of all("[data-i]")) e.textContent = (lang === "en" ? EN : TH)[e.dataset.i];
  $("lang").textContent = lang === "en" ? "ไทย" : "English"; $("lang").lang = lang === "en" ? "th" : "en";
  $("theme").setAttribute("aria-label", T("สลับโทนสว่างและมืด", "Switch between light and dark"));
  document.title = T("IngUn Downloader | แอพช่วยดาวน์โหลดไฟล์และวิดีโอ", "IngUn Downloader | Download files and video");
  drawShots(); drawSpeed(); drawPair(); drawGet();
}
for (const a of all("[data-repo]")) a.href = R.repo;
$("lang").addEventListener("click", () => { lang = lang === "en" ? "th" : "en"; save("lang", lang); draw(); });
$("theme").addEventListener("click", () => {
  const dark = root.dataset.theme ? root.dataset.theme === "dark" : matchMedia("(prefers-color-scheme:dark)").matches;
  save("theme", root.dataset.theme = dark ? "light" : "dark");
});
draw();
}
