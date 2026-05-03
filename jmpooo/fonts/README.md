Place bundled font files here (e.g., woff2).

Expected filenames (matching index.scss):
- ibm-plex-mono-latin-400.woff2
- ibm-plex-mono-latin-700.woff2

You can add files with these exact names, or rename them and update the
`@font-face` `src` URLs in `index.scss`.

Because Trunk processes URL references from CSS, any files under this `fonts/`
folder referenced from `index.scss` will be bundled into the output.
