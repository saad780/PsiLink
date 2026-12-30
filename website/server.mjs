// The PsiLink website: home, changelog and credits, with downloads from the build pipeline's GitHub
// releases. Only the homepage uses a browser script, for the map slideshow.
import { readFile } from 'node:fs/promises'
import http from 'node:http'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { builds, thirdParty } from './builds.mjs'
import { preferredPlatform } from './downloads.mjs'
import { openFeedback } from './feedback.mjs'
import { STYLESHEET, changelogPage, creditsPage, feedbackPage, homePage, notFoundPage } from './pages.mjs'

const PORT = Number(process.env.PORT ?? 8080)
const feedback = openFeedback(
  process.env.UNSPIRE_DATA_DIR || fileURLToPath(new URL('./data/', import.meta.url)),
  process.env.UNSPIRE_FEEDBACK_KEY,
)
const ASSETS = path.join(path.dirname(fileURLToPath(import.meta.url)), 'assets')
const TYPES = {
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
}

const SECURITY_HEADERS = {
  'content-security-policy':
    "default-src 'none'; style-src 'self'; font-src 'self'; img-src 'self' data:; base-uri 'none'; " +
    "form-action 'none'; frame-ancestors 'none'",
  'x-content-type-options': 'nosniff',
  'referrer-policy': 'strict-origin-when-cross-origin',
  'cross-origin-opener-policy': 'same-origin',
}

function send(res, status, body, headers = {}) {
  res.writeHead(status, { ...SECURITY_HEADERS, ...headers })
  res.end(body)
}

function html(res, status, body, headers = {}) {
  send(res, status, body, {
    'content-type': 'text/html; charset=utf-8',
    // The site's CSP forbids injected scripts. During a rolling deploy, an older instance
    // may also return a temporary 404 for assets referenced by a newer instance.
    'cache-control': status === 200 ? 'public, max-age=60, no-transform' : 'no-store, no-transform',
    ...headers,
  })
}

/** Builds, or none if GitHub can't be reached and nothing is cached: pages still render. */
async function safeBuilds() {
  try {
    return await builds()
  } catch {
    return []
  }
}

async function route(req, res) {
  const url = new URL(req.url ?? '/', 'http://localhost')
  if (url.pathname === '/feedback' || url.pathname === '/feedback/') {
    const headers = {
      'cache-control': 'no-store, no-transform',
      'x-robots-tag': 'noindex, nofollow, noarchive, nosnippet',
      'referrer-policy': 'no-referrer',
      'content-security-policy': SECURITY_HEADERS['content-security-policy'].replace("form-action 'none'", "form-action 'self'"),
    }
    if (req.method === 'POST') {
      const status = await feedback.submit(req)
      send(res, status, '', headers)
    } else if (req.method === 'GET' || req.method === 'HEAD') {
      send(res, 200, feedbackPage(feedback.list(url.searchParams)), {
        ...headers, 'content-type': 'text/html; charset=utf-8',
      })
    } else {
      send(res, 405, '', { ...headers, allow: 'GET, HEAD, POST' })
    }
    return
  }
  if (req.method !== 'GET' && req.method !== 'HEAD') {
    send(res, 405, '', { allow: 'GET, HEAD' })
    return
  }
  switch (url.pathname) {
    case '/':
      html(res, 200, homePage(await safeBuilds(), req.headers['user-agent']), {
        'content-security-policy': SECURITY_HEADERS['content-security-policy'] + "; script-src 'self'",
        vary: 'User-Agent',
        'cache-control': 'private, no-cache, no-transform',
      })
      return
    case '/changelog':
      html(res, 200, changelogPage(await safeBuilds()))
      return
    case '/credits': {
      let packages
      try {
        packages = await thirdParty()
      } catch {
        packages = undefined
      }
      html(res, 200, creditsPage(packages))
      return
    }
    case '/download':
    case '/download/windows':
    case '/download/linux': {
      const automatic = url.pathname === '/download'
      if (automatic) res.setHeader('vary', 'User-Agent')
      const platform = automatic
        ? preferredPlatform(req.headers['user-agent'])
        : url.pathname.split('/').at(-1)
      const latest = (await safeBuilds())[0]
      const installer = platform === 'linux' ? latest?.linux : latest?.installer
      if (automatic && (!platform || (latest && !installer))) {
        send(res, 302, '', { location: '/#downloads', 'cache-control': 'no-store' })
        return
      }
      if (!installer) {
        html(res, 503, notFoundPage('No build is available yet. Try again in a few minutes.'))
        return
      }
      send(res, 302, '', { location: installer.url, 'cache-control': 'no-store' })
      return
    }
    case '/healthz':
      send(res, 200, 'ok', { 'content-type': 'text/plain' })
      return
  }
  const asset = /^\/assets\/([a-z0-9-]+\.[a-z0-9]+)$/.exec(url.pathname)
  if (asset && Object.hasOwn(TYPES, path.extname(asset[1]))) {
    try {
      const body = await readFile(path.join(ASSETS, asset[1]))
      // During rolling deploys, an older instance can receive requests for the next CSS version.
      // Never populate that cache entry with this instance's stylesheet.
      const otherVersion = asset[1] === 'site.css' && url.pathname + url.search !== STYLESHEET
      send(res, 200, body, {
        'content-type': TYPES[path.extname(asset[1])],
        'cache-control': otherVersion ? 'no-store' : 'public, max-age=3600',
      })
    } catch {
      html(res, 404, notFoundPage())
    }
    return
  }
  html(res, 404, notFoundPage())
}

http
  .createServer((req, res) => {
    route(req, res).catch(err => {
      console.error(err)
      if (!res.headersSent) html(res, 500, notFoundPage('Something went wrong on our side.'))
    })
  })
  .listen(PORT, () => console.log(`PsiLink site on :${PORT}`))
