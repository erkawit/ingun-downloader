// Single place for release facts. This is the only file to edit when a release is ready.
// published: false hides every download link and the page says the app is in development.
// An empty url marks that platform as coming later. "more" lists other files for the same system: [label, url].
// Set published to true once the files are on the GitHub release, and check each size against the released file.
window.RELEASE = {
  published: false,
  repo: "https://github.com/erkawit/ingun-downloader",
  version: "",
  windows: { url: "", size: "", requires: "", more: [] },
  mac: { url: "", size: "", requires: "", more: [] },
  linux: { url: "", size: "", requires: "", more: [] },
  android: { url: "", size: "", requires: "", more: [] }
};
