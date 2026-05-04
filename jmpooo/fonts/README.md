Place bundled font files here if the app needs to ship webfont assets.

The stylesheet currently uses local system fonts only, so this directory is
not referenced by default. To bundle WOFF2 files, add them here and update the
`@font-face` `src` URLs in `styles/_variables.scss`.

Suggested filenames:
- ibm-plex-mono-latin-400.woff2
- ibm-plex-mono-latin-700.woff2

Because Trunk processes URL references from CSS, any files under this `fonts/`
folder referenced from the Sass files will be bundled into the output.
