import { type Hash, randomUUID } from 'node:crypto'
import { createReadStream, createWriteStream } from 'node:fs'
import { rename, rm } from 'node:fs/promises'
import { Readable, Transform } from 'node:stream'
import { pipeline } from 'node:stream/promises'
import type { ReadableStream as WebReadableStream } from 'node:stream/web'

const DOWNLOAD_IDLE_MS = 30_000

interface FileCheck {
  destination: string
  size: { exact: number } | { max: number }
  createHash: () => Hash
  expectedHash: string
  encoding: 'hex' | 'base64'
}

interface DownloadOptions extends FileCheck {
  request: (signal: AbortSignal) => Promise<Response>
  progress?: (bytes: number) => void
}

export async function hasVerifiedFile(check: FileCheck): Promise<boolean> {
  const { destination, size, expectedHash, encoding } = check
  const hash = check.createHash()
  const limit = 'exact' in size ? size.exact : size.max
  let received = 0
  try {
    for await (const chunk of createReadStream(destination)) {
      received += chunk.length
      if (received > limit) return false
      hash.update(chunk)
    }
  } catch {
    return false
  }
  return (!('exact' in size) || received === size.exact) && hash.digest(encoding) === expectedHash
}

/**
 * Stream to a sibling file so the game or installer can only see a complete, verified download.
 * Return HTTP failures to the caller so it can retry an expired map URL.
 */
export async function downloadVerifiedFile(options: DownloadOptions): Promise<Response> {
  const { destination, size, expectedHash, encoding, progress } = options
  const hash = options.createHash()
  const limit = 'exact' in size ? size.exact : size.max
  const partial = destination + '.' + randomUUID()
  const idle = new AbortController()
  const timer = setTimeout(() => idle.abort(), DOWNLOAD_IDLE_MS)
  try {
    const reply = await options.request(idle.signal)
    if (!reply.ok) {
      await reply.body?.cancel()
      return reply
    }
    if (!reply.body) throw new Error('Empty download response')

    let received = 0
    await pipeline(
      Readable.fromWeb(reply.body as WebReadableStream<Uint8Array>),
      new Transform({
        transform(chunk: Buffer, _, done) {
          received += chunk.length
          if (received > limit) return done(new Error('Download exceeds size limit'))
          timer.refresh()
          hash.update(chunk)
          progress?.(received)
          done(null, chunk)
        },
      }),
      createWriteStream(partial, { flags: 'wx' }),
      { signal: idle.signal },
    )
    if (('exact' in size && received !== size.exact) || hash.digest(encoding) !== expectedHash) {
      throw new Error('Download does not match the expected size or hash')
    }
    await rename(partial, destination)
    return reply
  } catch (err) {
    await rm(partial, { force: true }).catch(() => {})
    throw err
  } finally {
    clearTimeout(timer)
  }
}
