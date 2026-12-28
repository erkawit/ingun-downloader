# IngUn Downloader website

Static page, no build step. Vercel serves this folder (Root Directory: `website`).

- `index.html`: Thai text and structure. English text is in the `EN` object in `app.js`.
- `release.js`: download links, sizes and requirements. For a release, set `published: true` here. The download section and the hero buttons follow it.
- `style.css`: colours are at the top, each with a light and a dark value.
- `img/logo*`, the favicons and `img/og.png` come from the logo PlayCH supplied.

- `img/app/*.webp` show the interface of 0.1.0 (`ui/`) with sample data, in Thai and English, light and dark. Replace the set together when the interface changes.
- When the IngUn Browser version that hands downloads over is released, put its number in `browser` in `release.js`. The permission section follows it.

Preview: `python3 -m http.server -d website`
