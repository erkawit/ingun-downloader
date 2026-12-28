#!/usr/bin/env python3
"""Really updates an installed app from a server of its own: python3 update.py <program built with the feature testing> <Setup.exe, .dmg or .tar.gz>

Installs the app, so it is only for test machines.
"""
import hashlib
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time

binary, package = pathlib.Path(sys.argv[1]).absolute(), pathlib.Path(sys.argv[2]).absolute()
WINDOWS, MAC = sys.platform == "win32", sys.platform == "darwin"
# Resolved, because macOS starts apps under their real path.
root = pathlib.Path(tempfile.mkdtemp(prefix="ingun-update-")).resolve()
offer = {}


class Server(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path.endswith("/update.json"):
            asset = {"name": offer["name"], "size": len(offer["data"]), "sha256": hashlib.sha256(offer["data"]).hexdigest()}
            data = json.dumps({"version": "99.0.0", "notes": {"th": ["ทดสอบ"], "en": ["Test"]}, "files": {offer["kind"]: asset}}).encode()
        else:
            data = offer["data"]
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
threading.Thread(target=server.serve_forever, daemon=True).start()


def until(what, check, seconds=60):
    end = time.time() + seconds
    while not check():
        assert time.time() < end, f"timed out: {what}"
        time.sleep(0.2)


def alive(app):
    if WINDOWS:
        return app.name in subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {app.name}"], capture_output=True, text=True).stdout
    return subprocess.run(["pgrep", "-f", f"^{app}"], capture_output=True).returncode == 0


def end(app):
    subprocess.run(["taskkill", "/F", "/IM", app.name] if WINDOWS else ["pkill", "-f", f"^{app}"], capture_output=True)
    until("the app ends", lambda: not alive(app))


def update(app, name, kind, data):
    """Starts the test build at `app`, lets it load the update and installs it as the button does."""
    offer.update(name=name, kind=kind, data=data)
    before = app.read_bytes()
    profile = root / f"profile-{kind}"
    profile.mkdir()
    environment = {k: v for k, v in os.environ.items() if "proxy" not in k.lower()} | {"INGUN_PROFILE": str(profile), "INGUN_UPDATES": f"http://127.0.0.1:{server.server_port}"}
    process = subprocess.Popen([str(app)], env=environment)
    try:
        until("the update is loaded", lambda: (profile / "update" / name).exists() and (profile / "update" / name).stat().st_size == len(data))

        def press():
            # There is no answer while the window is still loading, so it is asked again.
            (profile / "did").unlink(missing_ok=True)
            (profile / "do.new").write_text("update.step==='ready'?(send('install'),'sent'):update.step", "utf-8")
            (profile / "do.new").replace(profile / "do")
            time.sleep(1)
            return process.poll() is not None or (profile / "did").exists() and "sent" in (profile / "did").read_text("utf-8")

        until("the install button", press)
        process.wait(60)
    finally:
        process.kill()
    until("the new version is there", lambda: app.exists() and app.read_bytes() != before, 120)
    until("the new version runs", lambda: alive(app))
    time.sleep(4)
    assert alive(app), "the new version did not stay open"
    end(app)
    print(f"ok  {kind}", flush=True)


if WINDOWS:
    folder = root / "portable"
    folder.mkdir()
    app = folder / "IngUnPortable.exe"
    shutil.copy(binary, app)
    # The same program with a different size stands for the new version.
    update(app, "new.exe", "windows-portable", binary.read_bytes() + b"new version")

    quiet = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]
    subprocess.run([str(package), *quiet, "/CURRENTUSER"], check=True)
    app = pathlib.Path(os.environ["LOCALAPPDATA"], "Programs", "IngUn Downloader", "IngUnDownloader.exe")
    shutil.copy(binary, app)
    update(app, package.name, "windows", package.read_bytes())
    subprocess.run([str(app.with_name("unins000.exe")), *quiet], check=True)
    until("the app is gone", lambda: not app.exists())
elif MAC:
    folder = root / "Applications"
    folder.mkdir()
    shutil.copytree(binary.parents[2], folder / "IngUn Downloader.app", symlinks=True)
    update(folder / "IngUn Downloader.app/Contents/MacOS/ingun-downloader", package.name, "macos", package.read_bytes())
    subprocess.run(["codesign", "--verify", "--strict", str(folder / "IngUn Downloader.app")], check=True)
    assert [p.name for p in folder.iterdir()] == ["IngUn Downloader.app"]
else:
    app = root / "bin" / "ingun-downloader"
    app.parent.mkdir()
    shutil.copy(binary, app)
    update(app, package.name, "linux", package.read_bytes())
shutil.rmtree(root, ignore_errors=True)
