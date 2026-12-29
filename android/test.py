#!/usr/bin/env python3
"""Uses the app on a connected device: python3 test.py <debug APK built with the feature testing> <stand-in APK> <release APK> <folder for screenshots>

Needs the package websocket-client. The stand-in takes the place of IngUn Browser, so this is only for test devices.
"""
import base64
import hashlib
import http.server
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys
import threading
import time
import traceback
import urllib.request

import websocket

apk, standin, release, shots = (pathlib.Path(p).absolute() for p in sys.argv[1:5])
shots.mkdir(parents=True, exist_ok=True)
APP, BROWSER, PORT = "com.ingun.downloader", "com.erkawit.ingunbrowser", 8123
BASE = f"http://127.0.0.1:{PORT}"
DATA = os.urandom(6 << 20)
begin = time.time()


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/update/latest/download/update.json":
            data = json.dumps({"version": "99.0.0", "notes": {"th": ["ทดสอบ"], "en": ["Test"]}, "files": {"android": {"name": "new.apk", "size": apk.stat().st_size, "sha256": hashlib.sha256(apk.read_bytes()).hexdigest()}}}).encode()
        elif self.path.endswith("/new.apk"):
            data = apk.read_bytes()
        elif self.path.startswith("/files/"):
            data = DATA
        else:
            self.send_error(404)
            return
        asked = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        whole, first = len(data), 0
        if asked:
            first = int(asked[1])
            data = data[first:int(asked[2]) + 1 if asked[2] else None]
        self.send_response(206 if asked else 200)
        if asked:
            self.send_header("Content-Range", f"bytes {first}-{first + len(data) - 1}/{whole}")
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        try:
            for at in range(0, len(data), 65536):
                self.wfile.write(data[at:at + 65536])
                time.sleep(0.08 if "slow" in self.path else 0)
        except OSError:
            self.close_connection = True


class Quiet(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def handle_error(self, *_):
        pass


def adb(*arguments, check=True):
    done = subprocess.run(["adb", *map(str, arguments)], capture_output=True, timeout=120)
    assert not check or done.returncode == 0, (arguments, done.stdout, done.stderr)
    return done.stdout.decode("utf-8", "replace")


def shell(*arguments, check=True):
    return adb("shell", shlex.join(map(str, arguments)), check=check)


def shot(name):
    time.sleep(0.8)
    (shots / f"{name}.png").write_bytes(subprocess.run(["adb", "exec-out", "screencap", "-p"], capture_output=True).stdout)


def until(what, check, seconds=40):
    end = time.time() + seconds
    while True:
        value = check()
        if value:
            return value
        assert time.time() < end, f"timed out: {what}"
        time.sleep(0.3)


def js(code, question=False):
    """Runs a script in the page that shows the question, or in the normal window."""
    try:
        pid = shell("pidof", APP).split()[0]
        adb("forward", "tcp:9333", f"localabstract:webview_devtools_remote_{pid}")
        with urllib.request.urlopen("http://127.0.0.1:9333/json", timeout=5) as answer:
            pages = json.load(answer)
        for page in pages:
            socket = websocket.create_connection(page["webSocketDebuggerUrl"], timeout=5, suppress_origin=True)
            try:
                def run(text):
                    socket.send(json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": text, "returnByValue": True}}))
                    return json.loads(socket.recv())["result"]["result"].get("value")

                if run("document.documentElement.classList.contains('only')") == question:
                    return run(code)
            finally:
                socket.close()
    except (OSError, IndexError, AssertionError, KeyError, websocket.WebSocketException):
        pass
    return None


def sees(text, question=False):
    return until(f"see {text}", lambda: text in (js("document.body.innerText", question) or ""))


def press(text, question=False):
    until(f"press {text}", lambda: js(f"(()=>{{const o=document.querySelector('dialog[open]')||document;const b=[...o.querySelectorAll('button')].find(b=>(b.innerText.trim()||b.title)==={json.dumps(text)});if(b)b.click();return !!b}})()", question))


def tap(*texts):
    """Presses a button of the system, if there is one."""
    shell("uiautomator", "dump", "/sdcard/w.xml", check=False)
    xml = shell("cat", "/sdcard/w.xml", check=False)
    for text in texts:
        at = re.search(rf'text="{text}"[^>]*?bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', xml, re.I)
        if at:
            a, b, c, d = map(int, at.groups())
            shell("input", "tap", (a + c) // 2, (b + d) // 2)


def focus():
    return " ".join(re.findall(r"mCurrentFocus=(.*)", shell("dumpsys", "window", check=False)))


def in_front(window):
    now = focus()
    # The home screen of a slow emulator may hang. The message about it lies over everything and takes the keys.
    if "Application Not Responding" in now and APP not in now:
        tap("Wait")
    return window in now


def heard():
    return re.findall(r"standin *: (.*)", adb("logcat", "-d", "-s", "standin:I"))


def browser(**job):
    adb("logcat", "-c")
    text = base64.b64encode(json.dumps({"v": 1, "kind": "file", "page": BASE + "/page", "title": "หน้าทดสอบ", **job}).encode()).decode()
    shell("am", "start", "-n", f"{BROWSER}/.BrowserActivity", "--es", "job", text)


def answer():
    line = until("an answer", lambda: [x for x in heard() if x.startswith("answer ")])[0][7:]
    return json.loads(line) if line != "none" else None


def saved(name):
    def look():
        return hashlib.sha256(DATA).hexdigest() in shell("sha256sum", f"/sdcard/Download/{name}", check=False)
    until(f"the file {name}", look)


def step(text):
    print(f"{time.time() - begin:6.1f} s  {text}", flush=True)


def run():
    step("installing")
    for package in (APP, BROWSER):
        adb("uninstall", package, check=False)
    shell("rm", "-rf", "/sdcard/Download/one.bin", "/sdcard/Download/two.bin", "/sdcard/Download/again.bin", "/sdcard/Download/slow.zip", check=False)
    adb("install", "-g", apk)
    adb("install", "-g", standin)
    adb("reverse", f"tcp:{PORT}", f"tcp:{PORT}")

    step("the browser hands over a file")
    browser(url=BASE + "/files/one.bin", name="one.bin", size=len(DATA))
    sees("IngUn Browser wants to download this file", True)
    shot("question")
    js("document.querySelector('#ask input[type=checkbox]').click()", True)
    press("Download", True)
    last = answer()
    assert last["state"] == "accepted" and last["token"], last
    saved("one.bin")

    step("the next one needs no question")
    browser(url=BASE + "/files/two.bin", token=last["token"])
    assert answer()["state"] == "accepted"
    saved("two.bin")

    step("the settings turn the question off and on")
    shell("am", "start", "-n", f"{APP}/.MainActivity")
    trust = "[...document.querySelectorAll('.set input[type=checkbox]')].find(i=>i.getAttribute('aria-label')?.includes('without asking'))"
    press("Settings")
    sees("Files start at once.")
    js(f"{trust}.click()")
    sees("The app asks you each time.")
    js(f"{trust}.click()")
    sees("Files start at once.")
    shot("trusted")
    browser(url=BASE + "/files/again.bin")
    assert answer()["state"] == "accepted"
    saved("again.bin")
    shell("am", "start", "-n", f"{APP}/.MainActivity")
    press("Settings")
    js(f"{trust}.click()")
    sees("The app asks you each time.")

    step("the user refuses")
    browser(url=BASE + "/files/three.bin")
    press("Cancel", True)
    assert answer()["state"] == "cancelled"
    browser(url=BASE + "/files/three.bin")
    sees("wants to download", True)
    # The page can be ready before its window gets the keys.
    until("the question has the focus", lambda: in_front("HandoffActivity"))
    shell("input", "keyevent", "BACK")
    assert answer()["state"] == "cancelled"
    browser(url=BASE + "/files/three.bin")
    press("Let the browser do it", True)
    assert answer()["state"] == "browser"

    step("the browser says that it is the default")
    browser(kind="state", default=True)
    assert answer()["state"] == "accepted"

    step("nobody else can hand over a job")
    shell("am", "start", "-n", f"{APP}/.MainActivity")
    press("Settings")
    js(f"{trust}.click()")
    sees("Files start at once.")
    job = json.dumps({"v": 1, "kind": "file", "url": BASE + "/files/evil.bin", "token": last["token"]})
    shell("am", "start", "-n", f"{APP}/.HandoffActivity", "-a", f"{APP}.ADD", "--es", "ingun.job", job)
    time.sleep(3)
    assert "evil" not in shell("ls", "/sdcard/Download")
    js("[...document.querySelectorAll('button')].find(b=>/^All\\b/.test(b.innerText.trim())).click()")
    until("the list", lambda: js("view") == "all")

    step("a shared link is a question")
    shell("am", "start", "-n", f"{APP}/.MainActivity", "-a", "android.intent.action.SEND", "-t", "text/plain", "--es", "android.intent.extra.TEXT", f"Look at this: {BASE}/files/slow.zip")
    sees("Download this file?")
    assert "evil" not in js("document.body.innerText")
    shot("shared")
    press("Download")
    sees("slow.zip")
    until("a notification", lambda: f"pkg={APP}" in shell("dumpsys", "notification", "--noredact"))
    shot("running")
    saved("slow.zip")
    sees("one.bin")
    until("the service ends", lambda: "DownloadService" not in shell("dumpsys", "activity", "services", APP))
    shot("list")

    step("settings")
    press("Settings")
    sees("This is the main downloader of IngUn Browser.")
    shell("cmd", "uimode", "night", "yes")
    until("a dark window", lambda: js("document.documentElement.classList.contains('dark')"))
    press("Settings")
    shot("settings-dark")
    assert js("document.documentElement.scrollWidth <= innerWidth")
    shell("cmd", "uimode", "night", "no")
    until("a light window", lambda: js("!document.documentElement.classList.contains('dark')"))
    adb("logcat", "-c")
    js("send('browserDefault')")
    until("the browser opens", lambda: "action com.ingun.browser.DOWNLOADER" in heard())

    step("a new version")
    shell("appops", "set", APP, "REQUEST_INSTALL_PACKAGES", "allow")
    installed = re.search(r"lastUpdateTime=(.*)", shell("dumpsys", "package", APP))[1]
    shell("am", "start", "-n", f"{APP}/.MainActivity")
    until("the update", lambda: js("update.step") == "ready")
    js("send('install')")

    def updated():
        if re.search(r"lastUpdateTime=(.*)", shell("dumpsys", "package", APP))[1] != installed:
            return True
        # Whether the system asks depends on its version.
        in_front("")
        tap("update", "install")
    until("the new version", updated, 90)
    # An app may not open itself again, so it leaves a notification.
    until("the notification", lambda: "IngUn Downloader is up to date" in shell("dumpsys", "notification", "--noredact"))
    shell("cmd", "statusbar", "expand-notifications")
    shot("updated")
    shell("cmd", "statusbar", "collapse")

    step("the release build")
    adb("uninstall", APP)
    adb("install", "-g", release)
    shell("am", "start", "-n", f"{APP}/.MainActivity", "-a", "android.intent.action.SEND", "-t", "text/plain", "--es", "android.intent.extra.TEXT", f"{BASE}/files/three.bin")

    def question():
        shell("uiautomator", "dump", "/sdcard/w.xml", check=False)
        return "Download this file?" in shell("cat", "/sdcard/w.xml", check=False)
    until("the question of the release build", question)
    shot("release")
    crash = adb("logcat", "-d", "-b", "crash")
    assert APP not in crash, crash
    step("done")


server = Quiet(("127.0.0.1", PORT), Server)
threading.Thread(target=server.serve_forever, daemon=True).start()
try:
    run()
except Exception:
    traceback.print_exc()
    shot("failure")
    print("Focus:", focus())
    print(js("document.body.innerText"), js("document.body.innerText", True))
    print(adb("logcat", "-d", "-b", "crash", check=False))
    print(adb("logcat", "-d", "-t", "150", check=False))
    sys.exit(1)
