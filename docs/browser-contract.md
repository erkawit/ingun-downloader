# IngUn Browser and IngUn Downloader

Version 1 of how the browser finds the app, asks the user, and hands over a download or a video. This file is the
reference for both repositories. Fields that a side does not know are ignored.

## Rules that must always hold

1. **The user agrees twice before anything is automatic.** The browser hands nothing over until the user turned it on in
   the browser. The app asks about every job until the user ticked "do not ask again" in the app's own window.
2. **No website can reach the app.** There is no custom URL scheme, no local web server or open port, no exported Android
   component with a `BROWSABLE` filter that takes jobs, and no message that a page can send.
3. **Nothing is silent.** A job that starts without a question still opens the app's progress window (Android: a
   notification).
4. **No job is lost.** The browser keeps its own download waiting until the app has said that the server gave it the file.
   Every other outcome means that the browser goes on by itself.
5. **Secrets stay out of sight.** Jobs go through stdin or an explicit intent, never the command line, a file or a log.

## Finding the app

| System | How |
|---|---|
| Windows | Uninstall key `{A3D5B0F4-6E0C-4C1B-8B57-2F9D61C7E48A}_is1`, then `IngUnDownloader.exe` in `InstallLocation` |
| macOS | Bundle identifier `com.ingun.downloader`, then `Contents/MacOS/ingun-downloader` in the bundle |
| Linux | `/usr/bin/ingun-downloader`, then `~/.local/bin/ingun-downloader` (for development builds of the browser) |
| Android | Package `com.ingun.downloader` |

## Handing over a job on the desktop

The browser runs the program with the arguments `--add -`, writes one line of JSON and closes stdin. It must run the
program itself (on macOS too, not through `open`), because the answer comes back on stdout. If the app is already open,
the new process passes the job on to it.

```json
{"v": 1, "kind": "file", "url": "https://example.com/a.zip", "name": "a.zip", "size": 1048576, "mime": "application/zip",
 "referrer": "https://example.com/page", "userAgent": "Mozilla/5.0 ...", "cookie": "a=1; b=2", "page": "https://example.com/page",
 "title": "Page title", "private": false, "token": ""}
```

| Field | Meaning |
|---|---|
| `v` | 1 |
| `kind` | `file`: a download that the engine started. `media`: a video or music that the user picked in the browser's own interface. `state`: see below |
| `url` | `http` or `https`, the address after redirects if the browser knows it. For `media`: an `.m3u8`, an `.mpd` or the file itself |
| `name`, `mime`, `size` | What the browser knows. Empty or 0 if unknown |
| `referrer`, `userAgent` | As the browser would send them |
| `cookie` | A ready `Cookie` header for the host of `url` only. The app drops it on a redirect to another host or from https to http, and keeps it only in memory |
| `page`, `title` | Where the user was. Shown in the question, and opened again when an address has expired |
| `private` | From a private window, which only hands over what the user picked. The app keeps no history of it and forgets it when it ends |
| `token` | What the app gave the browser earlier, see "Do not ask again" |

A line is at most 256 KiB. `blob:`, `data:` and the results of a form `POST` are not handed over; the browser keeps those.

### The answer

One line of JSON at a time on stdout:

1. Within 5 seconds: `{"v": 1, "state": "asking"}`. If this does not come, the browser ends the process and goes on by itself.
2. Later, as the last line, one of the following. There is no time limit, because the user may take a while.

| Last line | The browser |
|---|---|
| `{"v": 1, "state": "accepted", "token": "..."}` | cancels its own download. The app has the file's first bytes, so one-time links are safe |
| `{"v": 1, "state": "browser"}` | goes on by itself: the user chose so, or the server did not give the app the same file |
| `{"v": 1, "state": "cancelled"}` | cancels its own download: the user does not want the file |

If the process ends without a last line, or says anything else, that counts as `browser`. `accepted` may come without
"asking" before it. If the browser ends the process, the app takes the question back.

At most 20 questions wait at once. The app answers `browser` to more than that.

### Do not ask again

`token` in the answer is there only when the user ticked "do not ask again for IngUn Browser" in the app. The user can also
allow it in the app's settings. On a computer the next question then has the tick already, because the browser still needs
the token. On Android there is no further question: the system names the caller, and the app checks its certificate, so a
browser that passes both needs no token. The browser keeps
it with its settings, not in a synchronised or exported file, and sends it with later jobs. With a valid token the app starts
`file` jobs without a question. `media` jobs always ask, because the user picks the quality there. They
offer no "let the browser do it", since the browser cannot load a video by itself. The user can take the
permission back in the app, which makes the token worthless; the browser then simply gets `asking` again. A token never
goes to a page.

### Whether it is the default

When its setting changes, the browser sends
`{"v": 1, "kind": "state", "default": true}` (or `false`) the same way. The app only shows it, opens no window and answers
`{"v": 1, "state": "accepted"}`. If the app is not running it notes the value and ends.

## Turning it on

- The first time the browser starts a download while the app is there, it asks whether IngUn Downloader should take over
  downloads: always, only when I choose it, or no. Off is the default until the user answers. The setting can be changed
  later, and "download with IngUn Downloader" stays available for single files and found videos.
- The app has a button "Make this the default for IngUn Browser". It writes
  `{"v": 1, "wants": "default", "at": 1766812345}` to `browser.json` in its folder and opens the browser:

  | System | Folder |
  |---|---|
  | Windows | `%LOCALAPPDATA%\IngUn Downloader` |
  | macOS | `~/Library/Application Support/IngUn Downloader` |
  | Linux | `~/.local/share/IngUn Downloader` |

  The browser looks for the file when it starts and when one of its windows gets the focus, deletes it, and **asks** the
  user. The file never turns anything on by itself. One older than 10 minutes is ignored.
- On Android the button starts the browser's `BrowserActivity` with the action `com.ingun.browser.DOWNLOADER` and no data.
  Other apps can do that too, so here as well the browser only asks.

## Android

- An explicit intent to `com.ingun.downloader/.HandoffActivity` with the action `com.ingun.downloader.ADD` and the string
  extra `ingun.job`, holding the same JSON, started with `startActivityForResult`. (`MainActivity` cannot answer, because it
  runs in a task of its own.)
- The result is `RESULT_OK` with the string extra `ingun.answer`, holding the last line from above. Anything else counts as
  `browser`, except that the app always says `cancelled` itself when the user does not want the file.
- The app takes jobs only from `getCallingPackage()` equal to `com.erkawit.ingunbrowser`. An intent that was started
  without waiting for a result has no caller and is refused.
- The browser checks that the package `com.ingun.downloader` has the same signing certificate as itself before it sends
  `cookie` or `token`, and otherwise leaves both out. The app checks the browser the same way before it uses either.
- `kind: "state"` goes the same way and returns at once without a window.
- Links that other apps share with IngUn Downloader (`SEND`, `VIEW`) open its normal window, where the user has to press
  Download. They carry no cookies.

## Finding videos

The browser watches the addresses that a page loads: `.m3u8`, `.mpd`, media files and answers with a `video/*`, `audio/*`,
`application/vnd.apple.mpegurl` or `application/dash+xml` type. It offers what it found in its own interface, outside the
page, and sends one address per job after the user's click. Addresses are enough: the app reads the playlist, offers the
qualities, fetches the parts, and joins picture and sound into one MP4.

Protected streams (Widevine, PlayReady, FairPlay, SAMPLE-AES) cannot be downloaded. If the browser sees a page use
`requestMediaKeySystemAccess` and get a key session, it should not offer its videos. The app checks again and says so.
