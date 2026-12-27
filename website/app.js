{
const $ = id => document.getElementById(id), all = q => document.querySelectorAll(q), root = document.documentElement, R = window.RELEASE;
const EN = {
  skip:"Skip to content", n1:"Splitting files", n2:"Video in pages", n3:"Permission", n4:"Features", n5:"Download",
  h1:"Download big files, pause, and pick up where you left off", h2:"IngUn Downloader is an app for downloading files and the video embedded in web pages. It is in development for Windows, Mac, Linux and Android.",
  cta:"See development status", cap:"Mock-up of the app with sample files, sped up to show how it works. Try pausing and resuming.",
  s1:"Split a file into parts and download them together", s2:"Some servers limit the speed of each connection. Opening several at once makes fuller use of your internet.",
  s3:"If the server has no such limit, splitting makes nothing faster, and no app can download faster than the internet you have. Try it in this example.",
  s4:"Server", s5:"Limits each connection to 20 Mbps", s6:"No limit", s7:"Connections", s9:"Your internet, 100 Mbps", s8:"Calculated for a 1 GB file on a 100 Mbps line. Not a measurement of the app.",
  v1:"Found a video in a page? Choose to keep it", v2:"The app is designed to find video files embedded in a web page and let you choose the resolution before downloading.",
  v3:"Video protected with DRM, such as films and series on most streaming services, is not supported. Only download video you have the right to keep.", v5:"1 video found on this page",
  c1:"Works with IngUn Browser only when you allow it", c2:"The first time you use them together, you are asked whether downloads should go to this app. If you say no, the browser downloads files itself as usual.",
  c3:"Once allowed, you can make it your main download app, and change your mind later.", c4:"Meet IngUn Browser",
  c5:"Let IngUn Browser send downloads to IngUn Downloader?", c6:"Allow", c7:"Don’t allow", c8:"A mock-up. Pressing here changes nothing on your device.",
  f1:"Planned for the first version", f2:"This list may change before release, and some things may work differently on each system.",
  f3:"Any file type", f4:"Documents, music, video, archives or installers", f5:"Pause and resume", f6:"Continues from the same point when the server supports it",
  f7:"Queue", f8:"Add several files and let the app work through them", f9:"Main download app", f10:"Set it to take downloads in place of the one you use now",
  f11:"Updates inside the app", f12:"Get new versions without coming back to this site", f13:"Four systems", f14:"Windows, Mac, Linux and Android",
  d1:"The first version is in development", d2:"It is not open for download yet. When it is ready, the link for each system will be here.", d3:"Follow progress on GitHub",
  dn:"One coffee buys this project a little more time...", db:"Donate with Buy Me a Coffee", src:"Source code on GitHub", top:"Back to top"
};
const TH = {}; for (const e of all("[data-i]")) TH[e.dataset.i] = e.textContent;
const save = (k, v) => { try { localStorage[k] = v; } catch {} };
let lang = "th"; try { if (localStorage.lang === "en") lang = "en"; } catch {}
const T = (th, en) => lang === "en" ? en : th;
const icon = n => `<svg class="i" aria-hidden="true"><use href="#i-${n}"/></svg>`;

// Hero: a small download queue. Two files run at a time, and each part of a file fills on its own.
const SLOTS = 2, FAST = 6;
const start = () => [
  { th:"รูปทริปน่าน.zip", en:"nan-trip-photos.zip", k:"zip", c:"#5a2fd6", mb:1200, rate:1.5, s:"run", p:[.82, .64, .71, .5, .58, .43, .66, .37] },
  { th:"สอนทำข้าวซอย.mp4", en:"khao-soi-recipe.mp4", k:"video", c:"#c02bd4", mb:340, rate:1.4, s:"run", p:[.46, .3, .38, .22] },
  { th:"เพลงประกอบงาน.flac", en:"event-music.flac", k:"music", c:"#0a7d62", mb:96, rate:1.6, s:"queue", p:[0, 0, 0, 0] },
  { th:"รายงานประจำปี.pdf", en:"annual-report.pdf", k:"doc", c:"#0b62ff", mb:18, rate:1, s:"done", p:[1] }
];
let files = start();
const got = f => f.p.reduce((a, b) => a + b, 0) / f.p.length;
const size = mb => mb >= 1000 ? (mb / 1000).toFixed(1) + " GB" : mb + " MB";
const count = s => files.filter(f => f.s === s).length;
const finished = () => files.every(f => f.s === "done");
function meta(f) {
  if (f.s === "done") return T("เสร็จแล้ว ", "Done, ") + size(f.mb);
  const pc = Math.floor(got(f) * 100) + "%";
  if (f.s === "run") return `${pc}, ${(f.p.filter(x => x < 1).length * f.rate).toFixed(1)} MB/s`;
  return f.s === "pause" ? T(`หยุดไว้ที่ ${pc}`, `Paused at ${pc}`) : T("รอคิว", "Queued");
}
function drawRows() {
  const focus = document.activeElement?.dataset?.f;
  $("rows").innerHTML = files.map((f, i) => {
    const run = f.s === "run", name = T(f.th, f.en);
    return `<li data-s="${f.s}"><span class="kind" style="background:${f.c}">${icon(f.k)}</span><div><div class="nm"><b>${name}</b><span>${meta(f)}</span></div><div class="parts" aria-hidden="true">${f.p.map(x => `<i><b style="width:${x * 100}%"></b></i>`).join("")}</div></div>${f.s === "done" ? `<span class="done">${icon("check")}</span>` : `<button type="button" class="act" data-f="${i}" aria-label="${run ? T("หยุด", "Pause") : T("โหลดต่อ", "Resume")} ${name}">${icon(run ? "pause" : f.s === "queue" ? "wait" : "play")}</button>`}</li>`;
  }).join("");
  if (focus) (document.querySelector(`[data-f="${focus}"]`) || $("allbtn")).focus({ preventScroll:true });
  $("sum").textContent = finished() ? T("โหลดครบทุกไฟล์แล้ว", "All files downloaded") : T(`กำลังโหลด ${count("run")} ไฟล์ เสร็จแล้ว ${count("done")} ไฟล์`, `${count("run")} downloading, ${count("done")} done`);
  $("allbtn").textContent = finished() ? T("เล่นอีกครั้ง", "Play again") : count("run") ? T("หยุดทั้งหมด", "Pause all") : T("โหลดต่อทั้งหมด", "Resume all");
}
function fillSlots() { for (const f of files) if (f.s === "queue" && count("run") < SLOTS) f.s = "run"; }
function step(sec) {
  let changed = false;
  for (const f of files) if (f.s === "run") {
    f.p = f.p.map(x => Math.min(1, x + f.rate * sec / (f.mb / f.p.length)));
    if (f.p.every(x => x === 1)) { f.s = "done"; changed = true; }
  }
  if (changed) { fillSlots(); return drawRows(); }
  files.forEach((f, i) => {
    if (f.s !== "run") return;
    const li = $("rows").children[i];
    li.querySelector(".nm span").textContent = meta(f);
    li.querySelectorAll(".parts b").forEach((b, j) => b.style.width = f.p[j] * 100 + "%");
  });
}
$("rows").addEventListener("click", e => {
  const b = e.target.closest("[data-f]"); if (!b) return;
  const f = files[b.dataset.f];
  if (f.s === "run") { f.s = "pause"; fillSlots(); }
  else { // Starting one by hand puts the last running file back in the queue when both slots are taken.
    if (count("run") >= SLOTS) files.findLast(x => x.s === "run").s = "queue";
    f.s = "run";
  }
  drawRows();
});
$("allbtn").addEventListener("click", () => {
  if (finished()) files = start();
  else if (count("run")) { for (const f of files) if (f.s !== "done") f.s = "pause"; }
  else { for (const f of files) if (f.s === "pause") f.s = "queue"; fillSlots(); }
  drawRows();
});
let seen = true;
new IntersectionObserver(es => { seen = es.at(-1).isIntersecting; }).observe($("rows"));
const still = matchMedia("(prefers-reduced-motion:reduce)");
setInterval(() => { if (seen && !document.hidden && !still.matches) step(.25 * FAST); }, 250);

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

// Video found in a page
const QUAL = [["1080p", 340], ["720p", 180], ["480p", 95]];
let q = 0, grabbed = false;
function drawQual() {
  $("qual").setAttribute("aria-label", T("ความละเอียด", "Resolution"));
  $("qual").innerHTML = QUAL.map(([n, mb], i) => `<label><input type="radio" name="q" id="q${i}" value="${i}"${i === q ? " checked" : ""}>${n}<span>${mb} MB</span></label>`).join("");
  drawGrab();
}
function drawGrab() { $("grab").innerHTML = grabbed ? icon("check") + T("เพิ่มลงคิวแล้ว", "Added to the queue") : icon("down") + T("ดาวน์โหลด ", "Download ") + QUAL[q][0]; }
$("qual").addEventListener("change", e => { q = +e.target.value; grabbed = false; drawGrab(); });
$("grab").addEventListener("click", () => { grabbed = true; drawGrab(); });

// Permission
let answer = "";
function drawAsk() {
  $("link").className = answer;
  for (const b of $("ask").children) b.setAttribute("aria-pressed", b.dataset.a === answer);
  $("ans").textContent = answer === "yes" ? T("ไฟล์ที่กดดาวน์โหลดใน IngUn Browser จะมาอยู่ในคิวของแอพนี้", "Files you download in IngUn Browser will join this app’s queue.") : answer === "no" ? T("IngUn Browser จะดาวน์โหลดเองเหมือนเดิม และไม่ส่งอะไรมาที่แอพนี้", "IngUn Browser keeps downloading files itself and sends nothing to this app.") : T("ลองกดดูว่าแต่ละคำตอบมีผลอย่างไร", "Press an answer to see what it does.");
}
$("ask").addEventListener("click", e => { const b = e.target.closest("button"); if (b) { answer = b.dataset.a; drawAsk(); } });

// Downloads, from release.js
function drawGet() {
  const P = [["Windows", R.windows], ["Mac", R.mac], ["Linux", R.linux], ["Android", R.android]], open = p => R.published && p.url, ready = P.some(([, p]) => open(p));
  $("get").innerHTML = P.map(([n, p]) => `<div><h3>${n}</h3>${open(p)
    ? `<p>${[p.requires, p.size].filter(Boolean).join(", ")}</p><a class="btn" href="${p.url}">${T("ดาวน์โหลด", "Download")} ${R.version}</a>${p.more.map(([l, u]) => `<p><a href="${u}">${l}</a></p>`).join("")}`
    : `<p class="st">${ready ? T("เปิดให้ดาวน์โหลดภายหลัง", "Coming later") : T("กำลังพัฒนา", "In development")}</p>`}</div>`).join("");
  $("notes").href = R.repo;
  if (!ready) return;
  $("herodl").innerHTML = P.filter(([, p]) => open(p)).map(([n, p]) => `<a class="btn" href="${p.url}">${icon("down")}${T("ดาวน์โหลดสำหรับ", "Download for")} ${n}</a>`).join("");
  $("dh").textContent = T("ดาวน์โหลด IngUn Downloader", "Download IngUn Downloader");
  $("dp").textContent = T(`รุ่น ${R.version} เปิดให้ดาวน์โหลดแล้ว`, `Version ${R.version} is ready to download.`);
  $("notes").href = R.repo + "/releases/tag/v" + R.version; $("notes").textContent = T("ดูรายละเอียดรุ่นนี้บน GitHub", "See this version on GitHub");
}

function draw() {
  root.lang = lang;
  for (const e of all("[data-i]")) e.textContent = (lang === "en" ? EN : TH)[e.dataset.i];
  $("lang").textContent = lang === "en" ? "ไทย" : "English"; $("lang").lang = lang === "en" ? "th" : "en";
  $("theme").setAttribute("aria-label", T("สลับโทนสว่างและมืด", "Switch between light and dark"));
  document.title = T("IngUn Downloader | แอพช่วยดาวน์โหลดไฟล์และวิดีโอ", "IngUn Downloader | Download files and video");
  drawRows(); drawSpeed(); drawQual(); drawAsk(); drawGet();
}
for (const a of all("[data-repo]")) a.href = R.repo;
$("lang").addEventListener("click", () => { lang = lang === "en" ? "th" : "en"; save("lang", lang); draw(); });
$("theme").addEventListener("click", () => {
  const dark = root.dataset.theme ? root.dataset.theme === "dark" : matchMedia("(prefers-color-scheme:dark)").matches;
  save("theme", root.dataset.theme = dark ? "light" : "dark");
});
draw();
}
