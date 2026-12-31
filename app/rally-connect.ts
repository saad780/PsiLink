import { app, BrowserWindow, clipboard, dialog, net, Session, session } from 'electron'
import isDev from 'electron-is-dev'
import { createHash, randomUUID } from 'node:crypto'
import { readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { UNSPIRE_UPDATED_FLAG } from '../common/unspire-update'
import currentSession from './current-session'
import { resolveServerOrigin, serverAddress } from './rally-server'
import {
  privateCertificate,
  verifyAuthorityCertificate,
  verifyPrivateCertificate,
} from './rally-trust'
import { type ManualUpdateChecks, UnspireUpdater } from './unspire-updater'

/** Runs before the site renderer, without network access, preload or access to saved accounts. */
export async function chooseServer(checks: ManualUpdateChecks) {
  const file = path.join(app.getPath('userData'), 'servers.json')
  const previous = await readFile(file, 'utf8')
    .then(data => JSON.parse(data))
    .catch(() => null)
  const install = typeof previous?.install === 'string' ? previous.install : randomUUID()
  const addresses: string[] = Array.isArray(previous?.addresses)
    ? previous.addresses
        .map((a: unknown) => (typeof a === 'string' ? serverAddress(a) : undefined))
        .filter(Boolean)
        .slice(0, 8)
    : []
  const picker = new BrowserWindow({
    width: 525,
    height: 528,
    resizable: false,
    autoHideMenuBar: true,
    title: 'PsiLink',
    backgroundColor: '#0e0b17',
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  })
  picker.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
  const page = `<!doctype html><html lang="en"><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; form-action https://connect.invalid">
<title>PsiLink</title><style>
body{margin:0;padding:38px 40px;min-height:100vh;box-sizing:border-box;background:radial-gradient(ellipse 80% 55% at 85% -10%,rgb(116 72 240/.35),transparent 70%),#0e0b17;color:#f2eeff;font:15px system-ui}
header{display:flex;align-items:center;gap:14px;margin:0 0 8px}h1{margin:0;line-height:0}p{color:#b8afd6;margin:0 0 26px;letter-spacing:.3px}
label{color:#d3cdec}input,button{font:inherit;border-radius:8px;width:100%;padding:12px;box-sizing:border-box}
input{background:#191230;color:#f2eeff;border:1px solid #3a2482;margin:8px 0 14px;outline:none}input:focus{border-color:#7448f0;box-shadow:0 0 0 3px rgb(116 72 240/.3)}
button{border:0;background:linear-gradient(135deg,#7448f0,#5631c2);color:#fff;font-weight:600;letter-spacing:.4px;cursor:pointer}button:hover{filter:brightness(1.1)}
#status{display:block;margin-top:12px;color:#7ef0ff}
#updates{display:flex;align-items:center;justify-content:space-between;margin-top:10px;font-size:13px;color:#b8afd6}
#updates button{width:auto;padding:4px 0 4px 8px;color:#7ef0ff;background:transparent}
#updates button:hover{text-decoration:underline}
</style><header><svg xmlns="http://www.w3.org/2000/svg" width="44" height="44" viewBox="0 0 64 64"><defs><linearGradient id="psi-arms" x2="0" y2="1"><stop stop-color="#79f6ff"/><stop offset=".56" stop-color="#9480ff"/><stop offset="1" stop-color="#6434ef"/></linearGradient><linearGradient id="psi-axis" x2="0" y2="1"><stop stop-color="#ffffff"/><stop offset=".52" stop-color="#dacfff"/><stop offset="1" stop-color="#8250ff"/></linearGradient></defs><path fill="url(#psi-arms)" d="M2 6 17 16 20 30 32 38 44 30 47 16 62 6 54 35 32 50 10 35Z"/><path fill="#5122d2" d="M10 35 20 30 32 38 44 30 54 35 32 50Z"/><path fill="url(#psi-axis)" d="M32 1 39 12 37 51 32 63 27 51 25 12Z"/><path fill="#6c42ff" opacity=".33" d="M32 1 39 12 37 51 32 63Z"/></svg><h1 aria-label="PsiLink"><svg xmlns="http://www.w3.org/2000/svg" width="184" height="36" viewBox="0 0 118 20"><g fill="currentColor" fill-rule="evenodd"><path d="M0 19V1H12L15 4V10L12 13H4V19ZM4 5V9H11V5Z"/><path d="M20 19V15H31V12H23L20 9V4L23 1H35V5H24V8H32L35 11V16L32 19Z"/><path d="M40 19V1H44V19ZM50 1H54V15H64V19H50ZM69 19V1H73V19Z"/><path d="M79 19V1H83L91 12V1H95V19H91L83 8V19Z"/><path d="M101 19V1H105V8H107L113 1H118L110.5 10 118 19H113L107 12H105V19Z"/></g></svg></h1></header><p>Private multiplayer for StarCraft</p>
<form action="https://connect.invalid/"><label>Server address<input autofocus required autocomplete="off" spellcheck="false" name="ip" list="previous" placeholder="server.example.com or 192.0.2.1:443" maxlength="253" value="${addresses[0] ?? ''}"></label>
<datalist id="previous">${addresses.map(a => '<option value="' + a + '">').join('')}</datalist>
<button>Connect to server</button><button name="copy" value="1" style="margin-top:8px;background:#241d3a;color:#f2eeff">Copy server address</button><button formnovalidate name="lan" value="1" style="margin-top:18px;background:transparent;border:1px solid #66528d;color:#7ef0ff">Play on LAN</button>
${isDev ? '' : `<div id="updates">v${app.getVersion()}<button name="updates" value="1">Check for updates</button></div>`}
<output id="status" aria-live="polite"></output></form></html>`
  await picker.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(page))
  return new Promise<BrowserWindow | { lan: BrowserWindow } | undefined>(resolve => {
    picker.once('closed', () => resolve(undefined))
    let pending = false
    let offer: { origin: string; updater: UnspireUpdater } | undefined
    const status = (message: string) =>
      picker.webContents.executeJavaScript(
        'document.getElementById("status").textContent=' + JSON.stringify(message),
      )
    const checkUpdates = async (origin: string) => {
      // A deferred offer or failed download can be retried without polling the feed again.
      if (offer?.origin !== origin || !checks.retryAfterMs) {
        offer = undefined
        const updater = new UnspireUpdater({
          origin,
          session: session.defaultSession,
          reconnect: false,
          inGame: () => false,
          quit: () => app.quit(),
          publish: ({ phase, progress }) => {
            if (picker.isDestroyed()) return
            if (phase === 'downloading' && progress) {
              const percent = Math.floor((100 * progress.bytesTransferred) / progress.totalBytes)
              status(`Downloading update… ${percent}%`).catch(() => {})
            }
          },
        })
        const result = await checks.request(updater)
        if (picker.isDestroyed()) return
        if (result.status !== 'available') {
          const messages = {
            limited: `Check again in ${Math.ceil(result.retryAfterMs / 1000)} seconds.`,
            current: 'PsiLink is up to date on this server.',
            unavailable: 'This server does not offer updates.',
            invalid: 'Could not verify the update. Installation blocked.',
            failed: 'Could not check for updates. Check the server address.',
            busy: 'Update in progress.',
          }
          await status(messages[result.status])
          return
        }
        offer = { origin, updater }
      }
      const { updater } = offer
      const version = updater.state().version
      await status(`PsiLink ${version} is available.`)
      const { response } = await dialog.showMessageBox(picker, {
        type: 'info',
        message: `Update to PsiLink ${version}?`,
        detail: 'PsiLink will download the update and restart.',
        buttons: ['Update now', 'Later'],
        cancelId: 1,
      })
      if (response !== 0 || picker.isDestroyed()) return
      await updater.install()
      if (!picker.isDestroyed() && updater.state().phase === 'error') {
        await status('Update failed. Check for updates again to retry.')
      }
    }
    const submit = async (url: string) => {
      if (pending || !url.startsWith('https://connect.invalid/?')) return
      const params = new URL(url).searchParams
      if (params.has('lan')) {
        pending = true
        picker.hide()
        resolve({ lan: picker })
        return
      }
      const address = serverAddress(params.get('ip') ?? '')
      if (!address) {
        await status('Enter a server name or an IPv4 address with an optional port.')
        return
      }
      if (params.has('copy')) {
        await clipboard.writeText(address)
        await status('Server address copied.')
        return
      }
      pending = true
      try {
        const updating = !isDev && params.has('updates')
        await status(updating ? 'Checking for updates…' : 'Checking the server…')
        const origin = await resolveServerOrigin(address, (url, options) =>
          net.fetch(url, options),
        ).catch(() => undefined)
        if (picker.isDestroyed()) return
        if (!origin) {
          await status('Could not look up this server. Check the name or use its IP address.')
          return
        }
        const ip = new URL(origin).hostname
        const pin = await privateCertificate(ip)
        const configureTrust = (target: Session) => {
          target.setCertificateVerifyProc((req, done) => {
            // Preserve normal validation everywhere except the server being connected to.
            if (req.hostname !== ip) {
              done(req.errorCode)
              return
            }
            // Chromium knows neither the PsiLink authority nor a private self-signed leaf, so
            // ERR_CERT_AUTHORITY_INVALID is expected for both. A certificate the authority signed
            // is trusted for any server. Otherwise a certificate placed for this IP is required
            // when there is one, and Chromium's own public trust decides when there is none.
            const certificate = req.certificate.data
            const trusted =
              (req.errorCode === 0 || req.errorCode === -202) &&
              (verifyAuthorityCertificate(ip, certificate) ||
                (pin ? verifyPrivateCertificate(ip, pin, certificate) : req.errorCode === 0))
            done(trusted ? 0 : -2)
          })
        }
        configureTrust(session.defaultSession)
        if (updating) {
          await checkUpdates(origin)
          return
        }
        const reply = await net.fetch(origin + '/config', {
          redirect: 'error',
          signal: AbortSignal.timeout(8000),
        })
        if (!reply.ok || (await reply.json()).rallyRoomProtocol !== 1) {
          await status('This address is not a compatible PsiLink server.')
          return
        }
        if (picker.isDestroyed()) return
        await writeFile(
          file,
          JSON.stringify({
            install,
            addresses: [address, ...addresses.filter(a => a !== address)].slice(0, 8),
          }),
          { mode: 0o600 },
        )
        process.env.SB_SERVER = origin
        process.env.SB_SESSION = createHash('sha256')
          .update(JSON.stringify([install, process.env.SB_SESSION, origin]))
          .digest('hex')
          .slice(0, 24)
        configureTrust(currentSession())
        picker.hide()
        resolve(picker)
      } catch {
        if (!picker.isDestroyed())
          await status('Connection failed. Check the address and HTTPS certificate.')
      } finally {
        pending = false
      }
    }
    picker.webContents.on('will-navigate', (event, url) => {
      event.preventDefault()
      submit(url).catch(() => {
        if (!picker.isDestroyed()) picker.close()
      })
    })
    // Started again by the updater: reconnect to the server it was using, as Connect would.
    if (process.argv.includes(UNSPIRE_UPDATED_FLAG) && addresses[0]) {
      submit('https://connect.invalid/?ip=' + encodeURIComponent(addresses[0])).catch(() => {
        if (!picker.isDestroyed()) picker.close()
      })
    }
  })
}
