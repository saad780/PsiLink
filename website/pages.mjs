import { BRANCH, REPO } from './builds.mjs'
import { preferredPlatform } from './downloads.mjs'
import { CREDITS, FEATURES, GETTING_STARTED, TRADEMARKS } from './content.mjs'

const GITHUB = `https://github.com/${REPO}`
const SOURCE = `${GITHUB}/tree/${BRANCH}`
const LINUX_GUIDE = `${GITHUB}/blob/${BRANCH}/tools/linux/README.md`
const OPERATOR_GUIDE = `${GITHUB}/blob/${BRANCH}/deployment/unspire/README.md`
export const STYLESHEET = '/assets/site.css?v=7'

export function esc(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;')
}

function date(iso) {
  return new Date(iso).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    timeZone: 'UTC',
  })
}

function megabytes(bytes) {
  return `${Math.round(bytes / 1024 / 1024)} MB`
}

const WORDMARK = `<svg xmlns="http://www.w3.org/2000/svg" class="wordmark" aria-hidden="true" viewBox="0 0 118 20"><g fill="currentColor" fill-rule="evenodd"><path d="M0 19V1H12L15 4V10L12 13H4V19ZM4 5V9H11V5Z"/><path d="M20 19V15H31V12H23L20 9V4L23 1H35V5H24V8H32L35 11V16L32 19Z"/><path d="M40 19V1H44V19ZM50 1H54V15H64V19H50ZM69 19V1H73V19Z"/><path d="M79 19V1H83L91 12V1H95V19H91L83 8V19Z"/><path d="M101 19V1H105V8H107L113 1H118L110.5 10 118 19H113L107 12H105V19Z"/></g></svg>`

const WINDOWS = `<svg viewBox="0 0 20 20" width="19" height="19" fill="currentColor" aria-hidden="true"><path d="M0 0h9.4v9.4H0zm10.6 0H20v9.4h-9.4zM0 10.6h9.4V20H0zm10.6 0H20V20h-9.4z"/></svg>`
const DOWNLOAD = `<svg viewBox="0 0 20 20" width="19" height="19" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M10 1v12m-5-5 5 5 5-5M2 13v5h16v-5"/></svg>`
const EXPAND = `<svg viewBox="0 0 20 20" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><path d="M2 8V2h6m4 0h6v6m0 4v6h-6m-4 0H2v-6"/></svg>`
const LOGO = `<a class="lockup" href="/" aria-label="PsiLink home"><img src="/assets/mark.svg?v=2" alt="" width="32" height="32">${WORDMARK}</a>`

function layout({ title, description, active, body }) {
  const nav = [
    ['/#features', 'Features', 'features'],
    ['/#play', 'How to play', 'play'],
    ['/changelog', 'Changelog', 'changelog'],
    ['/credits', 'Credits', 'credits'],
  ]
    .map(
      ([href, label, key]) =>
        `<a href="${href}"${key === active ? ' aria-current="page"' : ''}>${label}</a>`,
    )
    .join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(title)}</title>
<meta name="description" content="${esc(description)}">
<meta property="og:site_name" content="PsiLink">
<meta property="og:image" content="https://psilink.phaise.com/assets/logo-and-text-1200x630.png">
<meta name="color-scheme" content="dark">
<link rel="icon" href="/assets/mark.svg?v=2" type="image/svg+xml">
<link rel="preload" href="/assets/sofia.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="${STYLESHEET}">
${active === 'home' ? '<script defer src="/assets/landscapes.js"></script>' : ''}
</head>
<body>
<a href="#main" class="skip">Skip to content</a>
<header class="site-header">
  <div class="wrap">
    ${LOGO}
    <nav aria-label="Main">${nav}</nav>
    <a class="github" href="${GITHUB}" aria-label="PsiLink on GitHub" rel="noopener">
      <img width="20" height="20" src="/assets/github.svg" alt=""><span>GitHub</span>
    </a>
  </div>
</header>
<main id="main" class="${active === 'home' ? 'home' : 'reference'}">
${body}
</main>
<footer class="site-footer">
  <div class="wrap">
    <div class="footer-line">
      ${LOGO}
      <a href="/changelog">Changelog</a>
      <a href="/credits">Credits</a>
      <a href="${SOURCE}" rel="noopener">Source code</a>
    </div>
    <p>PsiLink is a free, open-source fork of <a href="https://github.com/ShieldBattery/ShieldBattery" rel="noopener">ShieldBattery</a> under the <a href="${GITHUB}/blob/${BRANCH}/LICENSE">MIT License</a>.</p>
    <p class="fine">${esc(TRADEMARKS)}</p>
  </div>
</footer>
</body>
</html>`
}

function downloadBlock(latest, userAgent) {
  if (!latest) {
    return `<p class="unavailable">Download information is unavailable. <a href="${GITHUB}/releases">Check GitHub releases</a> or <a href="${SOURCE}">build from source</a>.</p>`
  }
  const platform = preferredPlatform(userAgent)
  const windows = `<a class="download" href="/download/windows">${WINDOWS}Download for Windows</a>`
  const linux = latest.linux
    ? `<a class="download" href="/download/linux">${DOWNLOAD}Download for Linux</a>`
    : ''
  const primary = platform === 'windows' ? windows : platform === 'linux' ? linux : ''
  const file = platform === 'linux' ? latest.linux : latest.installer
  const requirements = platform === 'linux' ? 'Linux x86-64 · Wine 11 recommended' : 'Windows 10 or 11'
  const details = primary
    ? `<span>${esc(megabytes(file.size))}</span><span>${requirements}</span>`
    : ''
  return `<div id="downloads">
  <div class="actions">
    ${primary || windows + linux}
    ${primary ? '<a class="guide-link" href="#play">How to play</a>' : ''}
  </div>
  <p class="download-note"><a href="/changelog" aria-label="PsiLink ${esc(latest.version)} release notes">v${esc(latest.version)}</a>${details}</p>
  <p class="all-downloads">
    ${primary && latest.linux ? '<a href="/download/windows">Windows (.exe)</a><a href="/download/linux">Linux (.zip)</a>' : ''}
    <a href="${LINUX_GUIDE}">Linux setup</a>
  </p>
</div>`
}

const LANDSCAPES = ['Ashworld', 'Jungle', 'Ice', 'Space']

function mapArt(initial) {
  const images = LANDSCAPES.map((name, i) => {
    const id = name.toLowerCase()
    return `<img class="${id}" src="/assets/${id}.webp" alt="" fetchpriority="${i === initial ? 'high' : 'low'}">`
  })
  return `<div class="terrain">${images.join('')}</div>`
}

function landscapes(initial) {
  return `<fieldset class="landscapes">
    <legend class="sr-only">Choose a map backdrop</legend>
    <button class="rotation" type="button" hidden>
      <svg viewBox="0 0 16 16" width="16" height="16" fill="currentColor" aria-hidden="true">
        <path class="pause" d="M3 2h4v12H3zM9 2h4v12H9z"/>
        <path class="play" d="M3 1v14l11-7z"/>
      </svg>
    </button>
    ${LANDSCAPES
      .map((name, i) => {
        const id = name.toLowerCase()
        return `<input class="sr-only" type="radio" name="landscape" autocomplete="off" aria-label="${name}" value="${id}" id="${id}"${i === initial ? ' checked' : ''}>
        <label for="${id}" title="${name}"><img width="64" height="40" src="/assets/${id}-thumb.webp" alt=""><span>${name}</span></label>`
      })
      .join('')}
  </fieldset>`
}

function racePreview() {
  const races = ['Terran', 'Zerg', 'Protoss']
  const choices = races.map((name, i) => {
    const id = name.toLowerCase()
    return `<input class="sr-only" type="radio" name="race" id="${id}" value="${id}"${i === 0 ? ' checked' : ''}>
      <label for="${id}"><img src="/assets/${id}.svg" width="26" height="26" alt="">${name}</label>
      <a class="capture" href="/assets/hud-${id}.webp" target="_blank" rel="noopener" aria-label="Open full-size ${name} HUD screenshot in a new tab">
        <img src="/assets/hud-${id}.webp" alt="${name} split console at 100% with a worker selected" width="1600" height="800"${i ? ' loading="lazy"' : ''}>
        <span>${EXPAND}</span>
      </a>`
  })
  return `<section class="showcase wrap" id="features" aria-labelledby="hud-heading">
  <div class="hud-copy">
    <h2 id="hud-heading">The split console</h2>
    <p>The minimap, unit panel and command grid sit in separate frames, leaving more of the battlefield visible.</p>
    <p>In HD, press <kbd>F10</kbd> to resize the console from 50% to 100% or turn on <strong>Race art</strong> for the frames shown here.</p>
  </div>
  <fieldset class="race-preview">
    <legend class="sr-only">Preview a race HUD</legend>
    ${choices.join('\n')}
  </fieldset>
</section>`
}

export function homePage(builds, userAgent = '') {
  const initial = Math.floor(Math.random() * LANDSCAPES.length)
  const steps = GETTING_STARTED.map(
    s => `<li><h3>${esc(s.title)}</h3><p>${esc(s.text)}</p></li>`,
  ).join('')
  const groups = FEATURES.map(
    g => `<details class="feature-group">
  <summary>${esc(g.title)}</summary>
  <dl>${g.items.map(f => `<div><dt>${esc(f.name)}</dt><dd>${esc(f.text)}</dd></div>`).join('')}</dl>
</details>`,
  ).join('\n')
  return layout({
    title: 'PsiLink — private multiplayer for StarCraft: Remastered',
    description:
      'Play StarCraft: Remastered with friends on LAN or a private server. Download PsiLink for Windows or Linux with Wine, preview the race HUDs and learn how to host a match.',
    active: 'home',
    body: `<section class="hero">
  ${mapArt(initial)}
  <div class="wrap">
    <div class="intro">
      <h1>StarCraft with<br>your friends.</h1>
      <p class="lead">PsiLink, formerly Unspire, is a free launcher for StarCraft: Remastered. Play on LAN or a private server. Keep the classic controls or select up to 48 units at once.</p>
      ${downloadBlock(builds[0], userAgent)}
    </div>
    ${landscapes(initial)}
  </div>
</section>
${racePreview()}
<section class="spread wrap">
  <div>
    <h2>Game settings</h2>
    <p>Choose <strong>Classic</strong> for the original controls or <strong>Casual</strong> for larger selections and extra shortcuts. Hosts can save their own mix as a preset.</p>
  </div>
  <div>${groups}</div>
</section>
<section class="spread wrap" id="play">
  <div><h2>How to play</h2>
    <p>For LAN play, each player needs the launcher and StarCraft. For internet play, run a private server on Linux with Docker Compose.</p>
    <a class="guide-link" href="${OPERATOR_GUIDE}#host-a-server">Server setup guide</a>
  </div>
  <ol class="steps">${steps}</ol>
</section>`,
  })
}

/** Release notes as the pipeline writes them: "- " lines become a list, other lines paragraphs. */
function notes(text) {
  const out = []
  let list = []
  const flush = () => {
    if (list.length) out.push(`<ul>${list.map(i => `<li>${esc(i)}</li>`).join('')}</ul>`)
    list = []
  }
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim()
    if (line.startsWith('- ')) {
      list.push(line.slice(2))
    } else {
      flush()
      if (line) out.push(`<p>${esc(line)}</p>`)
    }
  }
  flush()
  return out.join('')
}

export function feedbackPage({ messages, versions, query, version, current, pages, total }) {
  const filtered = query || version
  const url = n => {
    const params = new URLSearchParams()
    if (query) params.set('q', query)
    if (version) params.set('version', version)
    if (n > 1) params.set('page', String(n))
    return params.size ? '/feedback?' + esc(params) : '/feedback'
  }
  const options = versions.map(v =>
    `<option value="${esc(v)}"${v === version ? ' selected' : ''}>v${esc(v)}</option>`,
  ).join('')
  const entries = messages.map(({ id, created, player, version, message }) => {
    const time = created.slice(11, 16) + ' UTC'
    return `<article class="feedback-entry" id="message-${id}">
      <header>
        <strong>${esc(player ?? 'Name unavailable')}</strong>
        <a href="#message-${id}" aria-label="Message ${id}">#${id}</a>
        <span>v${esc(version)}</span>
        <time datetime="${esc(created)}">${date(created)} · ${esc(time)}</time>
      </header>
      <p dir="auto">${esc(message)}</p>
    </article>`
  }).join('')
  const empty = filtered
    ? '<p class="feedback-empty">No messages match these filters. <a href="/feedback">Show all feedback</a></p>'
    : '<p class="feedback-empty">No messages yet. When a player sends feedback from Home or the F10 menu, it will appear here.</p>'
  return layout({
    title: 'Player feedback — PsiLink',
    description: 'Player feedback sent from the PsiLink launcher.',
    active: 'feedback',
    body: `<section class="wrap feedback">
      <div class="page-head">
        <h1>Player feedback</h1>
        <p class="lead">Messages from the PsiLink launcher, newest first.</p>
      </div>
      <form action="/feedback" method="get" role="search">
        <input type="search" name="q" aria-label="Search by player or message" placeholder="Search by player or message" value="${esc(query)}" maxlength="160">
        <select name="version" aria-label="App version"><option value="">All versions</option>${options}</select>
        <button type="submit">Search</button>
      </form>
      <div class="feedback-summary">
        <span>${total} ${total === 1 ? 'message' : 'messages'}</span>
        <a href="${filtered ? '/feedback' : url(1)}">${filtered ? 'Clear filters' : 'Refresh'}</a>
      </div>
      ${entries || empty}
      ${pages > 1 ? `<nav class="feedback-pages" aria-label="Feedback pages">
        ${current > 1 ? `<a href="${url(current - 1)}">Newer</a>` : ''}
        <span>Page ${current} of ${pages}</span>
        ${current < pages ? `<a href="${url(current + 1)}">Older</a>` : ''}
      </nav>` : ''}
    </section>`,
  })
}

export function changelogPage(builds) {
  const entries = builds.length
    ? builds
        .map(
          (b, i) => `<article class="build wrap">
  <header>
    <h2>${esc(b.brand ?? 'PsiLink')} ${esc(b.version)}${i === 0 ? ' <span class="badge">Latest</span>' : ''}</h2>
    <p class="meta">${esc(date(b.date))} · <a href="${GITHUB}/commit/${esc(b.commit)}" rel="noopener"><code>${esc(b.commit.slice(0, 7))}</code></a> · <a href="${esc(b.page)}" rel="noopener">GitHub release</a></p>
    <a class="installer" href="${esc(b.installer.url)}">${WINDOWS}Windows (${esc(megabytes(b.installer.size))})</a>
    ${b.linux ? `<a class="installer" href="${esc(b.linux.url)}">Linux (${esc(megabytes(b.linux.size))})</a>` : ''}
  </header>
  <div class="notes">${notes(b.notes)}</div>
</article>`,
        )
        .join('\n')
    : '<p class="wrap">No release information is available right now.</p>'
  return layout({
    title: 'Changelog — PsiLink',
    description: 'Every PsiLink build, with what changed.',
    active: 'changelog',
    body: `<section class="page-head wrap">
  <h1>Changelog</h1>
  <p class="lead">Release notes and installers for each published build.</p>
</section>
${entries}`,
  })
}

function packageTable(title, packages) {
  if (!packages?.length) return ''
  const rows = packages
    .map(
      p =>
        `<tr><td>${p.url ? `<a href="${esc(p.url)}" rel="noopener nofollow">${esc(p.name)}</a>` : esc(p.name)}</td><td>${esc(p.version)}</td><td>${esc(p.license)}</td></tr>`,
    )
    .join('')
  return `<details class="packages">
  <summary>${esc(title)} <span class="count">${packages.length}</span></summary>
  <table><thead><tr><th>Name</th><th>Version</th><th>License</th></tr></thead><tbody>${rows}</tbody></table>
</details>`
}

export function creditsPage(thirdParty) {
  const sections = CREDITS.map(
    s => `<section class="credit-group wrap">
  <h2>${esc(s.title)}</h2>
  ${s.intro ? `<p>${esc(s.intro)}</p>` : ''}
  <ul class="credits">${s.items
    .map(
      c => `<li><h3>${c.url ? `<a href="${esc(c.url)}" rel="noopener">${esc(c.name)}</a>` : esc(c.name)}</h3>
    <div><p>${esc(c.text)}</p>${c.license ? `<p class="license">${esc(c.license)}</p>` : ''}</div></li>`,
    )
    .join('')}</ul>
</section>`,
  ).join('\n')
  const generated = thirdParty
    ? `<p>Every open-source package in PsiLink ${esc(thirdParty.version)} (<code>${esc(thirdParty.commit.slice(0, 7))}</code>), listed by the build itself. Each installer also carries the full license texts.</p>
${packageTable('Rust crates (game DLL)', thirdParty.rust)}
${packageTable('JavaScript packages (app, client and server)', thirdParty.npm)}`
    : `<p>The package list is unavailable right now. Each installer includes the full license texts.</p>`
  return layout({
    title: 'Credits — PsiLink',
    description: 'The projects, people and packages PsiLink is built on.',
    active: 'credits',
    body: `<section class="page-head wrap">
  <h1>Credits</h1>
  <p class="lead">The people, projects and licenses behind PsiLink.</p>
</section>
${sections}
<section class="credit-group wrap">
  <h2>Website assets</h2>
  <p>The map landscapes and race icons come from ShieldBattery. The game screenshots show PsiLink’s custom race consoles.</p>
  <p>Website fonts are subsets of <a href="/assets/inter-license.txt">Inter</a> and <a href="/assets/sofia-license.txt">Sofia Sans</a>, used under the SIL Open Font License.</p>
</section>
<section class="credit-group wrap">
  <h2>Open-source packages</h2>
  ${generated}
</section>`,
  })
}

export function notFoundPage(message = "That page doesn't exist.") {
  return layout({
    title: 'PsiLink',
    description: 'PsiLink',
    active: '',
    body: `<section class="page-head wrap"><h1>${esc(message)}</h1><p><a href="/">Back to the home page</a></p></section>`,
  })
}
