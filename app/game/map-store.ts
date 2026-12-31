import { net } from 'electron'
import isDev from 'electron-is-dev'
import { createHash } from 'node:crypto'
import { mkdir } from 'node:fs/promises'
import path from 'path'
import { MapDownloadOutcome, MapExtension, MAX_MAP_FILE_SIZE_BYTES } from '../../common/maps'
import { downloadVerifiedFile, hasVerifiedFile } from '../download-file'
import log from '../logger'

// Dev-only stand-ins for a member on a slow or broken connection, to see how lobbies and game
// launches treat someone who doesn't have the map yet. Dev instances share one map store, so a map
// the host already has would otherwise be ready for everyone at once. Both apply to every map this
// instance checks, whether or not it's already on disk.
/** `SB_MAP_DOWNLOAD_DELAY_MS`: how long each map check waits before it starts. */
const DEBUG_DOWNLOAD_DELAY_MS = isDev ? Number(process.env.SB_MAP_DOWNLOAD_DELAY_MS) || 0 : 0
/** `SB_MAP_DOWNLOAD_FAIL=1`: every map check fails (after the delay, if there is one). */
const DEBUG_DOWNLOAD_FAIL = isDev && process.env.SB_MAP_DOWNLOAD_FAIL === '1'

/**
 * The HTTP status the storage host answers a signed URL it won't honor with, which is what an
 * expired signature looks like.
 */
const URL_REJECTED_STATUS = 403

export class MapStore {
  private activeDownloads = new Map<string, Promise<MapDownloadOutcome>>()
  /**
   * The most recent URL each in-progress map was requested with. A request that joins a download
   * already under way may carry a newer signature than the one that started it, so a rejected URL
   * is retried with this one before the download gives up.
   */
  private latestUrls = new Map<string, string>()

  constructor(readonly basePath: string) {}

  getPath(mapHash: string, mapFormat: MapExtension): string {
    const b64 = Buffer.from(mapHash, 'hex').toString('base64')
    // Goal of dirs is twofold:
    // - Avoid a huge number of files in a single directory
    // - Get the resulting filename under 32 characters (necessary because BW checks this =/)
    const firstDir = mapHash.slice(0, 2)
    const secondDir = b64
    return path.join(this.basePath, firstDir, secondDir, `map.${mapFormat}`)
  }

  /**
   * Makes sure the map with `mapHash` is on disk, downloading it from `mapUrl` if it isn't. Requests
   * for a map that's already being checked or downloaded join that work rather than starting more.
   */
  async downloadMap(
    mapHash: string,
    mapFormat: MapExtension,
    mapUrl: string,
  ): Promise<MapDownloadOutcome> {
    this.latestUrls.set(mapHash, mapUrl)
    const active = this.activeDownloads.get(mapHash)
    if (active) return active

    const download = this.checkAndDownloadMap(mapHash, mapFormat, mapUrl)
    this.activeDownloads.set(mapHash, download)
    try {
      return await download
    } finally {
      this.activeDownloads.delete(mapHash)
      this.latestUrls.delete(mapHash)
    }
  }

  private async checkAndDownloadMap(
    mapHash: string,
    mapFormat: MapExtension,
    mapUrl: string,
  ): Promise<MapDownloadOutcome> {
    const mapPath = this.getPath(mapHash, mapFormat)

    try {
      if (DEBUG_DOWNLOAD_DELAY_MS) {
        log.verbose(`Delaying map download by ${DEBUG_DOWNLOAD_DELAY_MS} ms (debug knob)`)
        await new Promise(resolve => setTimeout(resolve, DEBUG_DOWNLOAD_DELAY_MS))
      }
      if (DEBUG_DOWNLOAD_FAIL) {
        throw new Error('Map download failed (debug knob)')
      }

      const file = {
        destination: mapPath,
        size: { max: MAX_MAP_FILE_SIZE_BYTES },
        createHash: () => createHash('sha256').update(mapFormat),
        expectedHash: mapHash,
        encoding: 'hex',
      } as const
      if (await hasVerifiedFile(file)) return 'downloaded'

      await mkdir(path.dirname(mapPath), { recursive: true })
      let url = mapUrl
      for (;;) {
        log.verbose(`Downloading map to ${mapPath}`)
        const reply = await downloadVerifiedFile({
          ...file,
          request: signal => net.fetch(url, { signal }),
        })
        if (reply.status === URL_REJECTED_STATUS) {
          const latestUrl = this.latestUrls.get(mapHash)!
          if (latestUrl !== url) {
            log.verbose('Map download URL was rejected, retrying with a newer one')
            url = latestUrl
            continue
          }

          log.warning('Map download URL was rejected, it has likely expired')
          return 'urlRejected'
        }
        if (!reply.ok)
          throw new Error(`Failed to download map: ${reply.status} ${reply.statusText}`)

        log.verbose(`Map download completed successfully`)
        return 'downloaded'
      }
    } catch (err) {
      log.error(`Error checking/downloading map: ${(err as any).stack ?? err}`)
      throw err
    }
  }
}
