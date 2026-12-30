# psilink.phaise.com

The PsiLink website includes downloads, features, setup instructions, a changelog and credits.
The dependency-free Node server picks a random map for each homepage load. A small homepage
script rotates the maps every five seconds and starts paused for visitors who prefer reduced
motion. The thumbnails also work without JavaScript. Builds, downloads and the changelog come from the
fork's GitHub releases tagged `psilink-<version>-<commit>`, which the build pipeline publishes for
every commit that changes the app (cached for five minutes). The credits page lists every package
from the newest build's `third-party.json`; edit `content.mjs` for the features and credits text.

Keep `unspire.phaise.com` routed to the same service so existing downloads, bookmarks and
feedback requests continue to work. The release reader accepts earlier `unspire-` tags and uses
the matching filenames for each release.

When the same release has a `PsiLink-Linux-<version>-<commit>.zip` asset, the home page
offers a primary button for the visitor's platform and shows both downloads. The `/download`
route detects Windows or Linux and sends other devices to the chooser. Use `/download/windows`
or `/download/linux` for explicit links. Each platform uses the latest release. Older versions
remain on the changelog with their own download links.

Run it locally with `node server.mjs` (port 8080, or `PORT`). `UNSPIRE_PREVIEW_BUILDS=<file.json>`
renders a list of builds from a file instead of GitHub, for previewing. The site is deployed from
this directory by its Dockerfile.

Run `node --test *.test.mjs` from this directory with Node 24 or newer to test the site.

The unlinked `/feedback` page lists messages from the launcher. Anyone who knows the address can
read them. The page requests no indexing or caching. It stores the player's in-game display name,
message, app version, timestamp and entry number. Search matches either the name or message.
The gateway obtains the name from the authenticated session and replaces any client-supplied
name header. The website rejects writes without a verified name. Separate login names, email
addresses, account IDs, logs and replays are excluded. Older entries remain unattributed.
The site strips ordinary IPv4 and IPv6 addresses from messages before saving them.

The private game gateway checks the player's live session before forwarding a POST over HTTPS.
To enable submissions, generate a random 32-byte secret encoded as 64 lowercase hex digits.
Set it as the website's runtime-only `UNSPIRE_FEEDBACK_KEY`. On the game server, place
`POST "<same secret>";` in `$RR_ROOT/tls/feedback-key.conf` with mode 0600. Keep the secret
out of the repository, builds and launcher. Validate and reload the gateway after changes.
Without the key, the gateway disables submission and the website rejects writes.

Mount a persistent volume at `/site/data`, writable by the container's `node` user. This stores
`feedback.sqlite` and its SQLite journal files across releases. Local runs default to
`website/data`. Set `UNSPIRE_DATA_DIR` to use a different directory. Back up the database with
SQLite's online backup facility or stop the service before copying the complete directory.

The map artwork is from `server/public/images/static-news` (ashworld0, ice0, jungle0 and space1).
Race icons come from `client/icons/starcraft` with the launcher colors from `client/styles/colors.ts`.
The HUD previews are 1600×800 WebP captures with Race art enabled, the console set to 100% and a
worker selected. The WOFF2 files are Latin subsets of the variable fonts in `game/files/fonts`.
Keep the license files alongside the web fonts.
