import { app, Session } from 'electron'
import { spawn } from 'node:child_process'
import { createHash } from 'node:crypto'
import { once } from 'node:events'
import { mkdir, rm, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { Readable } from 'node:stream'
import type { ReadableStream as WebReadableStream } from 'node:stream/web'
import { getErrorStack } from '../common/errors'
import {
  UnspireUpdatePhase,
  UnspireUpdateProgress,
  UnspireUpdateState,
  UpdateCheckResult,
} from '../common/unspire-update'
import { downloadVerifiedFile, hasVerifiedFile } from './download-file'
import logger from './logger'
import { installScript } from './unspire-install-script'
import { isNewerVersion, readUpdateManifest, UpdateManifest } from './unspire-update-manifest'

const FIRST_CHECK_DELAY_MS = 5_000
const CHECK_INTERVAL_MS = 30 * 60 * 1000
const MANUAL_CHECK_INTERVAL_MS = 60_000
const PROGRESS_INTERVAL_MS = 250
/** The signed manifest is a few hundred bytes; anything much larger isn't one. */
const MAX_MANIFEST_BYTES = 64 * 1024

async function readManifest(reply: Response) {
  if (!reply.body) return undefined
  const chunks: Buffer[] = []
  let size = 0
  for await (const chunk of Readable.fromWeb(reply.body as WebReadableStream<Uint8Array>)) {
    size += chunk.length
    if (size > MAX_MANIFEST_BYTES) throw new Error('Update manifest exceeds size limit')
    chunks.push(chunk)
  }
  return readUpdateManifest(Buffer.concat(chunks).toString())
}

export interface UnspireUpdaterOptions {
  /** The origin of the server PsiLink connected to, which offers updates at /updates/. */
  origin: string
  /** The session that trusts that server's certificate. */
  session: Session
  /** Whether a game is running: installing closes PsiLink, so it waits for the game to end. */
  inGame: () => boolean
  /** Tells the renderer where the update stands. */
  publish: (state: UnspireUpdateState) => void
  quit: (reason: string) => void
  /** The server picker has no active connection to restore after installation. */
  reconnect?: boolean
}

type CheckStatus = Exclude<UpdateCheckResult['status'], 'limited'>

/** One cooldown in the main process, shared by the server picker and connected window. */
export class ManualUpdateChecks {
  private nextCheck = 0

  get retryAfterMs() {
    return Math.max(0, Math.ceil(this.nextCheck - performance.now()))
  }

  async request(updater: UnspireUpdater): Promise<UpdateCheckResult> {
    const retryAfterMs = this.retryAfterMs
    if (retryAfterMs) return { status: 'limited', retryAfterMs }
    this.nextCheck = performance.now() + MANUAL_CHECK_INTERVAL_MS
    const status = await updater.check()
    return { status, retryAfterMs: this.retryAfterMs }
  }
}

/** Where updates are downloaded to, and their install script written. */
function updateDir() {
  return path.join(app.getPath('temp'), 'unspire-update')
}

/**
 * Finds, downloads and installs PsiLink updates the connected server offers. An update is only
 * installed if its manifest is signed by the PsiLink release key and the installer matches it.
 */
export class UnspireUpdater {
  private manifest: UpdateManifest | undefined
  private phase: UnspireUpdatePhase = 'none'
  private progress: UnspireUpdateProgress | undefined
  private cleanup?: Promise<void>
  private checking?: Promise<CheckStatus>
  private lastCheck = -Infinity

  constructor(private readonly options: UnspireUpdaterOptions) {}

  start() {
    this.publishState()
    // An installed update leaves its installer behind, since it ran from there while PsiLink was
    // closed. Wait for cleanup before writing a download into the same directory.
    this.cleanup = rm(updateDir(), { recursive: true, force: true }).catch(err => {
      logger.warning(`Couldn't remove an earlier update download: ${getErrorStack(err)}`)
    })
    const check = () => {
      // A manual check just before the scheduled poll already did its work.
      if (performance.now() - this.lastCheck < MANUAL_CHECK_INTERVAL_MS) return
      this.check().catch(err => {
        logger.error(`Error checking for a PsiLink update: ${getErrorStack(err)}`)
      })
    }
    setTimeout(check, FIRST_CHECK_DELAY_MS)
    setInterval(check, CHECK_INTERVAL_MS)
  }

  state(): UnspireUpdateState {
    return {
      phase: this.phase,
      canCheck: true,
      version: this.manifest?.version,
      required: this.manifest?.required ?? false,
      progress: this.progress,
      inGame: this.options.inGame(),
    }
  }

  private publishState() {
    this.options.publish(this.state())
  }

  gameStateChanged() {
    if (this.manifest) this.publishState()
  }

  private get busy() {
    return this.phase === 'downloading' || this.phase === 'installing'
  }

  async check(): Promise<CheckStatus> {
    if (this.busy) return 'busy'
    if (this.checking) return this.checking
    this.lastCheck = performance.now()
    this.checking = this.fetchManifest()
    try {
      return await this.checking
    } finally {
      this.checking = undefined
    }
  }

  private async fetchManifest(): Promise<CheckStatus> {
    try {
      const reply = await this.options.session.fetch(this.options.origin + '/updates/update.json', {
        cache: 'no-store',
        redirect: 'error',
        signal: AbortSignal.timeout(15_000),
      })
      if (!reply.ok) {
        await reply.body?.cancel()
        if (reply.status === 404) return 'unavailable'
        throw new Error(`HTTP ${reply.status}`)
      }
      const manifest = await readManifest(reply)
      // A player can accept the current offer while a periodic check is still in flight.
      if (this.busy) return 'busy'
      if (!manifest) {
        logger.warning('Ignoring an update manifest the PsiLink release key did not sign')
        return 'invalid'
      }
      if (!isNewerVersion(manifest.version, app.getVersion())) return 'current'
      if (
        manifest.version === this.manifest?.version &&
        manifest.sha512 === this.manifest.sha512 &&
        manifest.size === this.manifest.size
      ) {
        if (manifest.required !== this.manifest.required) {
          this.manifest = manifest
          this.publishState()
        }
        return 'available'
      }
      logger.info(`PsiLink ${manifest.version} is available`)
      this.manifest = manifest
      this.phase = 'available'
      this.progress = undefined
      this.publishState()
      return 'available'
    } catch (err) {
      logger.warning(`Checking for a PsiLink update failed: ${getErrorStack(err)}`)
      return 'failed'
    }
  }

  /** Downloads the update if it isn't yet, then installs it, unless a game is running. */
  async install() {
    const manifest = this.manifest
    if (!manifest || this.busy) return
    if (this.options.inGame()) {
      this.publishState()
      return
    }
    try {
      const installer = await this.download(manifest)
      const script = path.join(path.dirname(installer), 'install.cmd')
      await writeFile(
        script,
        installScript(installer, process.execPath, process.argv.slice(1), this.options.reconnect),
      )
      this.progress = undefined
      // Recheck after all file I/O, immediately before starting the installer.
      if (this.options.inGame()) {
        this.phase = 'available'
        this.publishState()
        return
      }
      this.phase = 'installing'
      this.publishState()
      logger.info(`Installing PsiLink ${manifest.version} and starting it again`)
      const child = spawn(process.env.ComSpec ?? 'cmd.exe', ['/d', '/c', script], {
        detached: true,
        stdio: 'ignore',
        windowsHide: true,
      })
      await once(child, 'spawn')
      child.unref()
      this.options.quit(`installing PsiLink ${manifest.version}`)
    } catch (err) {
      logger.error(`Updating PsiLink to ${manifest.version} failed: ${getErrorStack(err)}`)
      this.phase = 'error'
      this.progress = undefined
      this.publishState()
    }
  }

  private async download(manifest: UpdateManifest) {
    this.phase = 'downloading'
    this.progress = { bytesTransferred: 0, totalBytes: manifest.size, bytesPerSecond: 0 }
    this.publishState()

    await this.cleanup
    const dir = updateDir()
    const file = {
      destination: path.join(dir, manifest.file),
      size: { exact: manifest.size },
      createHash: () => createHash('sha512'),
      expectedHash: manifest.sha512,
      encoding: 'base64',
    } as const
    // A game may have started during the download. Verify the file again on a later install.
    if (await hasVerifiedFile(file)) return file.destination
    await rm(dir, { recursive: true, force: true })
    await mkdir(dir, { recursive: true })
    const started = Date.now()
    let reported = 0
    const reply = await downloadVerifiedFile({
      ...file,
      request: signal =>
        this.options.session.fetch(
          this.options.origin + '/updates/' + encodeURIComponent(manifest.file),
          { cache: 'no-store', redirect: 'error', signal },
        ),
      progress: received => {
        const now = Date.now()
        if (now - reported < PROGRESS_INTERVAL_MS) return
        reported = now
        this.progress = {
          bytesTransferred: received,
          totalBytes: manifest.size,
          bytesPerSecond: received / Math.max((now - started) / 1000, 0.001),
        }
        this.publishState()
      },
    })
    if (!reply.ok) throw new Error(`HTTP ${reply.status}`)
    return file.destination
  }
}
