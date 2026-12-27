# Settings for dmgbuild: the app on the left, the Applications folder on the right.
app = defines["app"]  # noqa: F821
files = [app]
symlinks = {"Applications": "/Applications"}
format = "ULFO"
window_rect = ((200, 160), (560, 340))
icon_size = 112
text_size = 13
icon_locations = {"IngUn Downloader.app": (150, 150), "Applications": (410, 150)}
background = "#ecebfd"
