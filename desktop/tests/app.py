#!/usr/bin/env python3
"""Uses the real app as a person and as IngUn Browser do: python3 app.py <program built with the feature testing> [folder for screenshots]"""
import hashlib
import http.server
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

program = os.path.abspath(sys.argv[1])
shots = pathlib.Path(sys.argv[2]) if len(sys.argv) > 2 else None
if shots:
    shots.mkdir(parents=True, exist_ok=True)
work = pathlib.Path(tempfile.mkdtemp(prefix="ingun-app-"))
profile, files = work / "p", work / "files"
profile.mkdir()
DATA = os.urandom(24 << 20)
slow = 1  # seconds for each 64 KiB, so that a download cannot end while a screenshot is taken


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/update/latest/download/update.json":
            data, first, total = update, 0, None
        elif path.startswith("/files/") or path.startswith("/update/"):
            asked = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
            whole = DATA if path.startswith("/files/") else package
            first = int(asked[1]) if asked else 0
            data, total = whole[first:int(asked[2]) + 1 if asked and asked[2] else None], len(whole) if asked else None
        elif path == "/films":
            data, first, total = b'<title>\xe0\xb9\x80\xe0\xb8\x97\xe0\xb8\xb5\xe0\xb9\x88\xe0\xb8\xa2\xe0\xb8\xa7\xe0\xb8\x97\xe0\xb8\xb0\xe0\xb9\x80\xe0\xb8\xa5</title><video src="/files/sea.mp4"></video><video src="/files/beach.mp4"></video>', 0, None
        else:
            self.send_error(404)
            return
        self.send_response(206 if total else 200)
        if total:
            self.send_header("Content-Range", f"bytes {first}-{first + len(data) - 1}/{total}")
        self.send_header("Content-Type", "text/html" if path == "/films" else "application/octet-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            for at in range(0, len(data), 65536):
                self.wfile.write(data[at:at + 65536])
                time.sleep(slow if "slow" in path else 0)
        except OSError:
            self.close_connection = True


class Quiet(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        pass


# An update for a kind of installation that can be replaced without rights. Installing is tested with the real packages.
package = b"new version"
KIND = {"win32": "windows-portable", "darwin": "macos"}.get(sys.platform, "linux")
update = json.dumps({"version": "99.0.0", "notes": {"th": ["ทดสอบ"], "en": ["Test"]}, "files": {KIND: {"name": "new.bin", "size": len(package), "sha256": hashlib.sha256(package).hexdigest()}}}).encode()

server = Quiet(("127.0.0.1", 0), Server)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{server.server_port}"
environment = {k: v for k, v in os.environ.items() if "proxy" not in k.lower()} | {"INGUN_PROFILE": str(profile), "INGUN_UPDATES": base + "/update"}
(profile / "settings.json").write_text(json.dumps({"folder": str(files), "lang": "th", "theme": "light"}))


def until(what, check, seconds=30):
    end = time.time() + seconds
    while True:
        value = check()
        if value:
            return value
        assert time.time() < end, f"timed out: {what}. Window: {js('document.body.innerText', 3)}"
        time.sleep(0.05)


def js(code, seconds=3):
    """Runs a script in the window. There is no answer while the window is still loading."""
    did = profile / "did"
    did.unlink(missing_ok=True)
    (profile / "do.new").write_text(code, "utf-8")
    (profile / "do.new").replace(profile / "do")
    end = time.time() + seconds
    while time.time() < end:
        try:
            text = did.read_text("utf-8")
            did.unlink(missing_ok=True)
            return json.loads(text) if text else None
        except (OSError, json.JSONDecodeError):
            time.sleep(0.02)
    return "no answer"


def sees(text):
    return until(f"see {text}", lambda: text in (js("document.body.innerText") or ""))


def press(text):
    until(f"press {text}", lambda: js(f"(()=>{{const o=document.querySelector('dialog[open]')||document;const b=[...o.querySelectorAll('button')].filter(b=>b.offsetParent||b.closest('dialog')).find(b=>(b.innerText.trim()||b.title).startsWith({json.dumps(text)}));if(b)b.click();return !!b}})()"))


def shot(name):
    if not shots:
        return
    time.sleep(0.6)
    path = str(shots / f"{name}.png")
    if sys.platform == "darwin":
        subprocess.run(["screencapture", "-x", path])
    elif sys.platform == "win32":
        subprocess.run(["powershell", "-Command", "Add-Type -A System.Windows.Forms,System.Drawing;$s=[Windows.Forms.Screen]::PrimaryScreen.Bounds;$b=New-Object Drawing.Bitmap $s.Width,$s.Height;[Drawing.Graphics]::FromImage($b).CopyFromScreen(0,0,0,0,$b.Size);$b.Save('" + path + "')"])
    else:
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "x11grab", "-video_size", "1100x760", "-i", os.environ["DISPLAY"], "-frames:v", "1", path])


def browser(**job):
    """Hands over a job as IngUn Browser does."""
    process = subprocess.Popen([program, "--add", "-"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", env=environment)
    process.stdin.write(json.dumps({"v": 1, "kind": "file", "page": base + "/films", "title": "หน้าทดสอบ", **job}) + "\n")
    process.stdin.close()
    return process


def answer(process):
    # A test must not wait forever.
    timer = threading.Timer(20, process.kill)
    timer.start()
    line = process.stdout.readline()
    timer.cancel()
    assert line, process.stderr.read()
    return json.loads(line)


def step(text):
    print(f"{time.time() - begin:6.1f} s  {text}", flush=True)


begin = time.time()
try:
    step("the browser hands over a file while the app is not running")
    first = browser(url=base + "/files/slow.zip", name="ภาพทะเล.zip", size=len(DATA))
    assert answer(first) == {"v": 1, "state": "asking"}
    assert time.time() - begin < 5, "the answer came too late"
    sees("IngUn Browser ขอดาวน์โหลดไฟล์นี้")
    shot("question")
    js("document.querySelector('#ask input[type=checkbox]').click()")
    press("ดาวน์โหลด")
    last = answer(first)
    assert last["state"] == "accepted" and last["token"], last
    assert first.wait(5) == 0
    sees("จาก 24.0 MB")
    time.sleep(1)
    shot("running")

    step("pausing and going on")
    press("หยุดชั่วคราว")
    sees("หยุดชั่วคราว ·")
    slow = 0.05
    press("โหลดต่อ")
    until("the file", lambda: (files / "ภาพทะเล.zip").exists())
    assert (files / "ภาพทะเล.zip").read_bytes() == DATA

    step("the next file needs no question")
    second = browser(url=base + "/files/second.bin", token=last["token"])
    assert [answer(second)["state"], answer(second)["state"]] == ["asking", "accepted"]
    until("the file", lambda: (files / "second.bin").exists())

    step("the browser takes a question back")
    third = browser(url=base + "/files/third.bin")
    answer(third)
    sees("ขอดาวน์โหลดไฟล์นี้")
    third.kill()
    until("the question goes away", lambda: js("!document.querySelector('#ask').open"))

    step("the user refuses, or leaves it to the browser")
    for button, state in (("ยกเลิก", "cancelled"), ("ให้เบราว์เซอร์โหลดเอง", "browser")):
        fourth = browser(url=base + "/files/fourth.bin")
        answer(fourth)
        press(button)
        assert answer(fourth)["state"] == state
    assert not (files / "fourth.bin").exists()

    step("a video that the user picked in the browser")
    fifth = browser(kind="media", url=base + "/files/wave.mp4")
    answer(fifth)
    sees("IngUn Browser ขอดาวน์โหลดวิดีโอนี้")
    assert "ให้เบราว์เซอร์โหลดเอง" not in js("document.querySelector('#ask').innerText"), "the browser cannot load it"
    press("ยกเลิก")
    assert answer(fifth)["state"] == "cancelled"

    step("a page with two videos")
    js(f"document.querySelector('#url').value='{base}/films'")
    press("ดาวน์โหลด")
    sees("เลือกวิดีโอที่จะดาวน์โหลด")
    shot("found")
    press("ถัดไป")
    sees("ดาวน์โหลดวิดีโอนี้?")
    press("ดาวน์โหลด")
    until("the video", lambda: (files / "sea.mp4").exists())

    step("a second start only shows the window")
    again = subprocess.run([program, base + "/files/fifth.pdf"], env=environment, timeout=20)
    assert again.returncode == 0
    sees("ดาวน์โหลดไฟล์นี้?")
    press("ยกเลิก")

    step("a fault is explained")
    js(f"document.querySelector('#url').value='{base}/nothing.zip'")
    press("ดาวน์โหลด")
    sees("ไม่มีไฟล์นี้ในเซิร์ฟเวอร์แล้ว")
    press("ปิด")

    step("settings, English and dark")
    press("ตั้งค่า")
    sees("รุ่น 99.0.0 พร้อมติดตั้ง")
    js("send('set',{key:'lang',value:'en'});send('set',{key:'theme',value:'dark'})")
    sees("Version 99.0.0 is ready")
    until("a dark window", lambda: js("document.documentElement.classList.contains('dark')"))
    shot("settings")
    trust = "[...document.querySelectorAll('.set input[type=checkbox]')].find(i=>i.getAttribute('aria-label')?.includes('without asking'))"
    js(f"{trust}.click()")
    sees("The app asks you each time.")
    js(f"{trust}.click()")
    sees("There is one more question")
    fourth = browser(url=base + "/files/fourth.bin", token=last["token"])
    assert answer(fourth)["state"] == "asking"
    until("the tick", lambda: js("document.querySelector('#ask input[type=checkbox]')?.checked"))
    press("Download")
    fresh = answer(fourth)
    assert fresh["state"] == "accepted" and fresh["token"] not in ("", last["token"]), fresh
    press("Settings")
    sees("Files start at once.")
    shot("trusted")
    press("All")
    sees("sea.mp4")
    shot("list")
    assert js("document.documentElement.scrollWidth <= innerWidth")

    step("the browser says that it is the default")
    assert answer(browser(kind="state", default=True))["state"] == "accepted"
    until("the setting", lambda: json.loads((profile / "settings.json").read_text("utf-8"))["browser_default"] == "yes")
    assert (profile / "update/new.bin").read_bytes() == package
finally:
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/F", "/IM", os.path.basename(program)], capture_output=True)
    else:
        subprocess.run(["pkill", "-f", f"^{program}"])
time.sleep(1)
step("telling the default without the app")
assert answer(browser(kind="state", default=False))["state"] == "accepted"
assert json.loads((profile / "settings.json").read_text("utf-8"))["browser_default"] == "no"
shutil.rmtree(work, ignore_errors=True)
step("done")
