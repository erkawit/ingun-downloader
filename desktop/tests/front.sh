#!/bin/sh
# Checks on Linux that a question from the browser opens in front of a maximized window.
# Usage: xvfb-run -a dbus-run-session sh desktop/tests/front.sh PROGRAM   (needs openbox, xterm, x11-utils)
set -e
INGUN_PROFILE=$(mktemp -d)
export INGUN_PROFILE GDK_BACKEND=x11
openbox & manager=$!
sleep 1
xterm -maximized & cover=$!
trap 'kill $manager $cover' EXIT
sleep 2
echo '{"v":1,"kind":"file","url":"http://127.0.0.1:9/a.zip"}' | timeout 15 "$1" --add - &
for _ in 1 2 3 4 5 6 7 8 9 10; do
    sleep 1
    top=$(xprop -root _NET_CLIENT_LIST_STACKING | grep -o '0x[0-9a-f]*' | tail -1)
    if xprop -id "$top" WM_NAME | grep -q 'IngUn Downloader'; then
        echo "The question is in front."
        exit 0
    fi
done
echo "The question is behind the other window."
exit 1
