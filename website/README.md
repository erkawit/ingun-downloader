# IngUn Downloader website

Static page, no build step. Vercel serves this folder (Root Directory: `website`).

- `index.html`: Thai text and structure. English text is in the `EN` object in `app.js`.
- `release.js`: download links, sizes and requirements. For a release, set `published: true` here. The download section and the hero buttons follow it.
- `style.css`: colours are at the top, each with a light and a dark value.
- `img/logo*`, the favicons and `img/og.png` come from the logo PlayCH supplied.

The app window, the video page and the permission dialog are drawn mock-ups. On the first release, check the text against what the app does (`h`, `v`, `c` and `f` keys), and add how to open an unsigned installer if it needs that.

Preview: `python3 -m http.server -d website`
