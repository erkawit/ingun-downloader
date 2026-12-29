#!/usr/bin/env python3
"""Loads files and videos from a server that misbehaves: python3 core.py <drive program> [name of a test]

Needs ffmpeg and ffprobe for the videos.
"""
import hashlib
import http.server
import json
import os
import pathlib
import queue
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor

drive = os.path.abspath(sys.argv[1])
work = pathlib.Path(tempfile.mkdtemp(prefix="ingun-core-"))
media = work / "media"
media.mkdir()
BIG = os.urandom(12 << 20)
SMALL = os.urandom(300_000)
used, open_now, most_open, hits = set(), 0, {}, {}
lock = threading.Lock()


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, status, data=b"", headers=()):
        self.send_response(status)
        for name, value in headers:
            self.send_header(name, value)
        if not any(n == "Content-Length" for n, _ in headers) and not any(n == "Transfer-Encoding" for n, _ in headers):
            self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def part(self, data, headers=(), slow=0, cut=None):
        """Sends a file or a range of it, slowly or only up to a point."""
        asked = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        first, last = 0, len(data) - 1
        if asked:
            first, last = int(asked[1]), min(int(asked[2] or last), last)
            headers = [*headers, ("Content-Range", f"bytes {first}-{last}/{len(data)}")]
        self.send_response(206 if asked else 200)
        for name, value in [*headers, ("Content-Length", str(last - first + 1))]:
            self.send_header(name, value)
        self.end_headers()
        for at in range(first, last + 1, 65536):
            if cut is not None and at - first >= cut:
                self.close_connection = True
                return
            self.wfile.write(data[at:min(at + 65536, last + 1)])
            time.sleep(slow)

    def do_GET(self):
        global open_now
        path, _, query = self.path.partition("?")
        with lock:
            hits[path] = hits.get(path, 0) + 1
        try:
            self.route(path, query)
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True

    def route(self, path, query):
        global open_now
        if path == "/big.bin":
            with lock:
                open_now += 1
                most_open["big"] = max(most_open.get("big", 0), open_now)
            try:
                self.part(BIG, [("ETag", '"1"')], slow=0.01)
            finally:
                with lock:
                    open_now -= 1
        elif path == "/slow.bin":
            self.part(BIG, [("ETag", '"1"')], slow=0.05)
        elif path == "/cut.bin":
            self.part(BIG, [("ETag", '"1"')], cut=700_000)
        elif path == "/two.bin":
            with lock:
                busy = most_open.get("two", 0)
                if busy < 2:
                    most_open["two"] = busy + 1
            if busy >= 2:
                return self.answer(503)
            try:
                self.part(BIG, slow=0.01)
            finally:
                with lock:
                    most_open["two"] -= 1
        elif path == "/plain.php":
            self.answer(200, SMALL, [("Content-Disposition", "attachment; filename*=UTF-8''%E0%B8%A3%E0%B8%B2%E0%B8%A2%E0%B8%87%E0%B8%B2%E0%B8%99.pdf")])
        elif path == "/chunked":
            self.answer(200, b"".join(b"%x\r\n%s\r\n" % (len(p), p) for p in (SMALL[:100_000], SMALL[100_000:])) + b"0\r\n\r\n", [("Transfer-Encoding", "chunked"), ("Content-Type", "application/zip")])
        elif path == "/empty.txt":
            self.answer(416 if "Range" in self.headers else 200)
        elif path == "/once.bin":
            with lock:
                again = "once" in used
                used.add("once")
            self.answer(403) if again else self.part(SMALL)
        elif path == "/login.bin":
            self.part(SMALL) if "k=1" in self.headers.get("Cookie", "") else self.answer(200, b"<html>log in", [("Content-Type", "text/html")])
        elif path == "/away":
            self.answer(302, headers=[("Location", f"http://localhost:{port}/cookie-echo")])
        elif path == "/cookie-echo":
            self.answer(200, repr((self.headers.get("Cookie"), self.headers.get("Referer"))).encode(), [("Content-Type", "text/plain")])
        elif path == "/changing.bin":
            with lock:
                new = "changed" in used
            data, mark = (BIG[::-1], '"2"') if new else (BIG, '"1"')
            same = self.headers.get("If-Range", mark) == mark
            if not same:
                del self.headers["Range"]
            self.part(data, [("ETag", mark)], slow=0.06)
        elif path == "/page":
            self.answer(200, b'<title>My film</title><iframe src="/player"></iframe>', [("Content-Type", "text/html; charset=utf-8")])
        elif path == "/player":
            self.answer(200, b'<script>play({src:"\\/media\\/split\\/main.m3u8"})</script>', [("Content-Type", "text/html")])
        elif path.startswith("/media/") and (media / path[7:]).is_file():
            self.part((media / path[7:]).read_bytes())
        else:
            self.answer(404)


class Quiet(http.server.ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 64

    def handle_error(self, *_):
        pass


server = Quiet(("127.0.0.1", 0), Server)
port = server.server_port
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{port}"


class App:
    def __init__(self, name, folder=None):
        self.dir = folder or work / name
        self.dir.mkdir(exist_ok=True)
        self.files = self.dir / "files"
        environment = {k: v for k, v in os.environ.items() if "proxy" not in k.lower()}
        self.process = subprocess.Popen([drive, str(self.dir)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, env=environment)
        self.messages, self.last = queue.Queue(), {}
        threading.Thread(target=self.read, daemon=True).start()
        self.wait("up")

    def read(self):
        for line in self.process.stdout:
            # The last line may be cut off when the program ends.
            if line.endswith("\n"):
                self.messages.put(json.loads(line))

    def send(self, c, **more):
        self.process.stdin.write(json.dumps({"c": c, **more}) + "\n")
        self.process.stdin.flush()

    def wait(self, kind, fits=lambda m: True, seconds=60):
        end = time.time() + seconds
        while True:
            try:
                message = self.messages.get(timeout=max(0.01, end - time.time()))
            except queue.Empty:
                raise AssertionError(f"no {kind} came. Last: {json.dumps(self.last)[:1500]}") from None
            self.last[message["type"]] = message
            if message["type"] == kind and fits(message):
                return message

    def question(self, step="ready"):
        return self.wait("questions", lambda m: m["questions"] and m["questions"][-1]["step"] == step)["questions"][-1]

    def get(self, path, **accept):
        self.send("add", urls=base + path)
        question = self.question()
        self.send("accept", id=question["id"], **accept)
        return question

    def ended(self, ok=True):
        message = self.wait("ended")
        assert message["ok"] == ok, message
        return pathlib.Path(message["path"]) if ok else message

    def offer(self, path, known=False, **job):
        self.send("offer", known=known, job={"v": 1, "kind": "file", "url": base + path, **job})

    def close(self):
        self.process.stdin.close()
        assert self.process.wait(10) == 0


def same(path, data):
    got = path.read_bytes()
    assert hashlib.sha256(got).digest() == hashlib.sha256(data).digest(), f"{path} is wrong: {len(got)} of {len(data)} bytes"
    assert not list(path.parent.glob("*.ingundl")), "something was left behind"


def test_connections():
    app = App("connections")
    app.get("/big.bin")
    same(app.ended(), BIG)
    assert most_open["big"] >= 6, most_open
    app.close()


def test_breaks():
    app = App("breaks")
    app.get("/cut.bin")
    same(app.ended(), BIG)
    app.close()


def test_few_connections():
    app = App("few")
    app.get("/two.bin")
    same(app.ended(), BIG)
    app.close()


def test_pause_and_new_start():
    app = App("pause")
    question = app.get("/slow.bin")
    app.wait("progress", lambda m: m["items"][0]["got"] > 2 << 20)
    app.send("pause", id=question["id"])
    paused = app.wait("items", lambda m: m["items"][0]["state"] == "paused" and m["items"][0]["got"] > 0)["items"][0]
    assert paused["size"] == len(BIG)
    app.send("resume", id=question["id"])
    more = app.wait("progress", lambda m: m["items"][0]["got"] > paused["got"] + (1 << 20))["items"][0]
    app.close()
    # It goes on by itself, and not from the beginning.
    app = App("pause", app.dir)
    first = app.wait("progress", lambda m: m["items"][0]["got"] > 0)["items"][0]
    assert first["got"] >= more["got"] * 0.9, (first, more)
    same(app.ended(), BIG)
    app.close()


def test_changed_file():
    app = App("changed")
    question = app.get("/changing.bin")
    app.wait("progress", lambda m: m["items"][0]["got"] > 1 << 20)
    app.send("pause", id=question["id"])
    app.wait("items", lambda m: m["items"][0]["state"] == "paused" and m["items"][0]["got"] > 0)
    used.add("changed")
    app.send("resume", id=question["id"])
    same(app.ended(), BIG[::-1])
    app.close()


def test_simple_servers():
    app = App("simple")
    app.get("/plain.php")
    path = app.ended()
    assert path.name == "รายงาน.pdf", path
    same(path, SMALL)
    app.get("/plain.php")
    assert app.ended().name == "รายงาน (1).pdf"
    app.get("/chunked")
    path = app.ended()
    assert path.name == "chunked.zip", path
    same(path, SMALL)
    app.get("/empty.txt")
    same(app.ended(), b"")
    app.send("add", urls=base + "/nothing.zip")
    assert app.question("failed")["error"] == "gone"
    app.send("add", urls="ftp://a.example/x")
    app.wait("notice")
    app.close()


def test_limit():
    app = App("limit")
    app.send("set", key="limit", value=2048)
    app.get("/big.bin")
    begin = time.time()
    app.wait("progress", lambda m: m["items"][0]["got"] > 6 << 20)
    assert 2 < time.time() - begin < 5, time.time() - begin
    app.send("set", key="limit", value=0)
    same(app.ended(), BIG)
    app.close()


def test_queue():
    app = App("queue")
    app.send("set", key="parallel", value=1)
    app.send("add", urls=f"{base}/plain.php {base}/chunked\n{base}/big.bin")
    names = {app.ended().name for _ in range(3)}
    assert names == {"plain.php", "chunked", "big.bin"}, names
    app.close()


def test_browser():
    app = App("browser")
    # The user agrees. The link works once, so the app must use its first answer.
    app.offer("/once.bin", size=len(SMALL), page=base + "/page", token="wrong")
    question = app.question()
    assert question["browser"] and question["page"] == base + "/page"
    app.send("accept", id=question["id"], always=True)
    token = app.wait("answer")
    assert token["state"] == "accepted" and len(token["token"]) == 32
    same(app.ended(), SMALL)
    settings = app.last["settings"]["settings"]
    assert settings["trusted"] and token["token"] not in json.dumps(app.last)[:0] + json.dumps(settings)
    # With the token there is no question, but a message for the progress window.
    app.offer("/login.bin", cookie="k=1", token=token["token"], mime="application/octet-stream")
    assert app.wait("answer")["state"] == "accepted"
    assert app.wait("started")["browser"]
    same(app.ended(), SMALL)
    # Without the cookie the server sends a page. The browser has the right file.
    app.offer("/login.bin", mime="application/octet-stream", token=token["token"])
    assert app.wait("answer")["state"] == "browser"
    app.offer("/once.bin")
    assert app.wait("answer")["state"] == "browser"
    # A video always asks.
    app.offer("/media/muxed/main.m3u8", kind="media", token=token["token"], title="Film: 1/2")
    question = app.question()
    assert question["name"] == "Film_ 1_2.mp4", question
    app.send("decline", id=question["id"])
    assert app.wait("answer")["state"] == "cancelled"
    # The permission can be taken back.
    app.send("set", key="trusted", value=False)
    app.offer("/chunked", token=token["token"])
    question = app.question()
    app.send("browser", id=question["id"])
    assert app.wait("answer")["state"] == "browser"
    # It can be given in the settings. A browser that the system does not vouch for gets the token with one more question.
    app.offer("/chunked", known=True)
    question = app.question()
    assert not question["always"]
    app.send("decline", id=question["id"])
    app.wait("answer")
    app.send("set", key="trusted", value=True)
    app.offer("/chunked", known=True)
    assert app.wait("answer")["state"] == "accepted"
    app.ended()
    assert app.last["settings"]["settings"]["confirm"]
    app.offer("/media/muxed/main.m3u8", kind="media", known=True)
    question = app.question()
    assert not question["always"]
    app.send("decline", id=question["id"])
    app.wait("answer")
    app.offer("/chunked", token=token["token"])
    question = app.question()
    assert question["always"]
    app.send("accept", id=question["id"], always=True, anew=True)
    new = app.wait("answer")
    assert new["token"] and new["token"] != token["token"]
    app.ended()
    settings = app.last["settings"]["settings"]
    assert settings["trusted"] and not settings["confirm"]
    app.offer("/chunked", token=new["token"])
    assert app.wait("answer")["state"] == "accepted"
    app.ended()
    app.send("set", key="trusted", value=False)
    app.offer("/chunked")
    question = app.question()
    app.send("withdraw", id=question["id"])
    app.wait("questions", lambda m: not m["questions"])
    for wrong in ({"url": "file:///etc/passwd"}, {"kind": "other"}, {"v": 2}):
        app.send("offer", job={"v": 1, "kind": "file", "url": base + "/chunked", **wrong})
        assert app.wait("answer")["state"] == "browser"
    app.send("offer", job={"v": 1, "kind": "state", "default": True})
    assert app.wait("answer")["state"] == "accepted" and app.last["settings"]["settings"]["browser_default"] == "yes"
    app.close()


def test_cookies_stay():
    app = App("cookies")
    app.offer("/cookie-echo", cookie="k=1", referrer=base + "/page")
    app.send("accept", id=app.question()["id"])
    assert app.ended().read_text() == repr(("k=1", base + "/page"))
    app.offer("/away", cookie="k=1")
    app.send("accept", id=app.question()["id"])
    assert app.ended().read_text() == repr((None, None))
    app.offer("/slow.bin", cookie="secret=77")
    app.send("accept", id=app.question()["id"])
    app.wait("progress", lambda m: m["items"][0]["got"] > 1 << 20)
    app.close()
    assert not any(b"secret" in f.read_bytes() for f in (app.dir / "data").iterdir()), "a cookie is on the disk"


def test_private():
    app = App("private")
    app.offer("/chunked", private=True)
    app.send("accept", id=app.question()["id"])
    app.ended()
    app.offer("/slow.bin", private=True)
    app.send("accept", id=app.question()["id"])
    app.wait("progress", lambda m: m["items"][0]["got"] > 1 << 20)
    app.close()
    assert json.loads((app.dir / "data/downloads.json").read_text()) == []
    assert [f.name for f in app.files.iterdir()] == ["chunked.zip"]


def test_removing():
    app = App("removing")
    question = app.get("/slow.bin")
    app.wait("progress", lambda m: m["items"][0]["got"] > 1 << 20)
    app.send("remove", id=question["id"])
    app.wait("items", lambda m: not m["items"])
    end = time.time() + 5
    while list(app.files.iterdir()):
        assert time.time() < end, "the part is still there"
        time.sleep(0.1)
    app.close()


def test_same_file_again():
    app = App("again")
    question = app.get("/slow.bin")
    app.wait("progress", lambda m: m["items"][0]["got"] > 3 << 20)
    app.send("pause", id=question["id"])
    app.wait("items", lambda m: m["items"][0]["state"] == "paused" and m["items"][0]["got"] > 0)
    app.send("add", urls=base + "/slow.bin")
    again = app.question()
    assert again["again"]
    app.send("accept", id=again["id"])
    same(app.ended(), BIG)
    assert len(app.last["items"]["items"]) == 1
    app.close()


# Videos

def ffmpeg(*arguments, folder):
    (media / folder).mkdir(exist_ok=True)
    subprocess.run(["ffmpeg", "-v", "error", "-y", *arguments], check=True, cwd=media / folder)


PICTURE = ["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25:duration=12"]
SOUND = ["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=12"]
X264 = ["-c:v", "libx264", "-preset", "ultrafast", "-bf", "2", "-g", "50", "-c:a", "aac"]
HLS = ["-f", "hls", "-hls_time", "2", "-hls_playlist_type", "vod"]


def make_videos():
    (media / "key").write_bytes(bytes(range(16)))
    (media / "keyinfo").write_text(f"{base}/media/key\n{media}/key\n")
    jobs = [
        lambda: ffmpeg(*PICTURE, *SOUND, *X264, *HLS, "main.m3u8", folder="muxed"),
        lambda: ffmpeg(*PICTURE, *SOUND, *X264, *HLS, "-hls_key_info_file", str(media / "keyinfo"), "main.m3u8", folder="locked"),
        lambda: ffmpeg(*PICTURE, *SOUND, *X264, *HLS, "-hls_segment_type", "fmp4", "-hls_flags", "single_file", "main.m3u8", folder="ranges"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-map", "0", "-map", "1", *X264, *HLS, "-hls_segment_type", "fmp4", "-var_stream_map", "a:0,agroup:s,default:yes v:0,agroup:s", "-master_pl_name", "main.m3u8", "-hls_segment_filename", "p%v-%d.m4s", "-hls_fmp4_init_filename", "i%v.mp4", "v%v.m3u8", folder="split"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-map", "0", "-map", "1", *X264, *HLS, "-var_stream_map", "a:0,agroup:s,default:yes v:0,agroup:s", "-master_pl_name", "main.m3u8", "-hls_segment_filename", "p%v-%d.ts", "v%v.m3u8", folder="splitts"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-map", "0", "-map", "1", *X264, "-f", "dash", "-seg_duration", "2", "main.mpd", folder="dash"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-map", "0", "-map", "1", *X264, "-f", "dash", "-seg_duration", "2", "-single_file", "1", "-use_timeline", "0", "-use_template", "0", "main.mpd", folder="dashfile"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error", "-c:a", "libmp3lame", *HLS, "main.m3u8", folder="hevc"),
        lambda: ffmpeg(*PICTURE, *SOUND, "-c:v", "mpeg2video", "-c:a", "mp2", *HLS, "main.m3u8", folder="old"),
        lambda: ffmpeg(*SOUND, "-c:a", "aac", "-vn", *HLS, "-hls_segment_filename", "p%d.aac", "main.m3u8", folder="sound"),
    ]
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda j: j(), jobs))
    # The same video twice, the second time with its own clock.
    (media / "twice").mkdir()
    lines = (media / "muxed/main.m3u8").read_text().replace("main", "../muxed/main").splitlines()
    pieces = lines[next(i for i, l in enumerate(lines) if l.startswith("#EXTINF")):-1]
    (media / "twice/main.m3u8").write_text("\n".join(lines[:-1] + ["#EXT-X-DISCONTINUITY"] + pieces + ["#EXT-X-ENDLIST"]))
    (media / "drm").mkdir()
    (media / "drm/main.m3u8").write_text('#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI="skd://x",KEYFORMAT="com.apple.streamingkeydelivery"\n#EXTINF:2,\na.ts\n#EXT-X-ENDLIST\n')
    (media / "live").mkdir()
    (media / "live/main.m3u8").write_text("#EXTM3U\n#EXTINF:2,\na.ts\n")


def probe(path):
    text = subprocess.run(["ffprobe", "-v", "error", "-count_frames", "-show_streams", "-show_format", "-of", "json", str(path)], check=True, capture_output=True, text=True)
    assert not text.stderr, text.stderr
    found = json.loads(text.stdout)
    # Decoding must work without a single complaint.
    log = subprocess.run(["ffmpeg", "-v", "warning", "-i", str(path), "-f", "null", "-"], check=True, capture_output=True, text=True).stderr
    assert not log, log[:1000]
    return {s["codec_type"]: s for s in found["streams"]}, float(found["format"]["duration"])


def video(name, seconds=12.0, frames=300, address="main.m3u8", codec="h264", sound="aac"):
    app = App("video-" + name)
    app.get(f"/media/{name}/{address}")
    path = app.ended()
    assert path.suffix == ".mp4", path
    streams, length = probe(path)
    picture, tone = streams["video"], streams["audio"]
    assert (picture["codec_name"], picture["width"], picture["height"]) == (codec, 320, 180), picture
    assert int(picture["nb_read_frames"]) == frames, picture["nb_read_frames"]
    assert tone["codec_name"] == sound
    assert abs(length - seconds) < 0.15, length
    start = [float(s["start_time"]) for s in (picture, tone)]
    assert max(start) < 0.12, start
    assert abs(float(tone["duration"]) - seconds) < 0.15, tone["duration"]
    assert not list(app.files.glob("*.ingundl")), "pieces were left behind"
    app.close()


def test_hls(): video("muxed")
def test_hls_with_key(): video("locked")
def test_hls_ranges(): video("ranges")
def test_hls_sound_apart(): video("split")
def test_hls_sound_apart_ts(): video("splitts")
def test_hls_two_clocks(): video("twice", 24, 600)
def test_hls_hevc_mp3(): video("hevc", codec="hevc", sound="mp3")
def test_dash(): video("dash", address="main.mpd")
def test_dash_one_file(): video("dashfile", address="main.mpd")


def test_old_codecs():
    app = App("old")
    app.get("/media/old/main.m3u8")
    path = app.ended()
    assert path.suffix == ".ts"
    app.close()


def test_only_sound():
    app = App("sound")
    app.get("/media/sound/main.m3u8")
    path = app.ended()
    assert path.suffix == ".m4a", path
    streams, length = probe(path)
    assert list(streams) == ["audio"] and abs(length - 12) < 0.15, length
    app.get("/media/split/main.m3u8", sound=True)
    path = app.ended()
    assert path.suffix == ".m4a" and list(probe(path)[0]) == ["audio"], path
    app.close()


def test_page_with_video():
    app = App("page")
    app.send("add", urls=base + "/page")
    question = app.question()
    assert question["title"] == "My film" and [f["kind"] for f in question["found"]] == ["stream"], question
    app.send("pick", id=question["id"], url=question["found"][0]["url"])
    question = app.wait("questions", lambda m: m["questions"][0]["choices"])["questions"][0]
    assert question["name"] == "My film.mp4" and question["choices"][0]["height"] == 180, question
    app.send("accept", id=question["id"])
    assert app.ended().name == "My film.mp4"
    app.close()


def test_protected_and_live():
    app = App("protected")
    for name, error in (("drm", "drm"), ("live", "live")):
        app.send("add", urls=f"{base}/media/{name}/main.m3u8")
        question = app.question("failed")
        assert question["error"] == error
        app.send("decline", id=question["id"])
        app.wait("questions", lambda m: not m["questions"])
    app.close()


def run(name):
    begin = time.time()
    try:
        globals()[name]()
        return name, None, time.time() - begin
    except Exception as e:
        import traceback
        return name, traceback.format_exc(limit=-3), time.time() - begin


tests = [n for n in list(globals()) if n.startswith("test_") and (len(sys.argv) < 3 or n in sys.argv[2:])]
make_videos()
bad = 0
with ThreadPoolExecutor(4) as pool:
    for name, error, seconds in pool.map(run, tests):
        print(f"{'FAILED' if error else 'ok':7}{name} ({seconds:.1f} s)", flush=True)
        if error:
            bad += 1
            print(error)
if bad:
    print(f"{bad} of {len(tests)} failed. The files are in {work}")
else:
    shutil.rmtree(work)
sys.exit(bool(bad))
