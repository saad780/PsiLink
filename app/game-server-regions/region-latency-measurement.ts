import crypto from 'node:crypto'
import dgram from 'node:dgram'
import { lookup } from 'node:dns/promises'
import net from 'node:net'
import { setTimeout as delay } from 'node:timers/promises'
import { GameServerRegion, RegionLatency } from '../../common/game-server-regions'
import { monotonicNow } from '../time/monotonic-now'

// This module deliberately avoids the app's shared logger: it initializes eagerly against a real
// Electron process, which makes anything that statically imports it unloadable under plain Node.
// Routine measurement failures are reported through return values; only genuinely unexpected
// errors are logged, straight to the console.

// NOTE: We take the median, so this should generally be odd.
export const BEACON_PING_ATTEMPTS = 5
// Beacons rate-limit to ~3 datagrams/sec per sender.
export const BEACON_ATTEMPT_SPACING_MS = 400
export const FALLBACK_PING_ATTEMPTS = 3
export const ATTEMPT_TIMEOUT_MS = 2000

export interface MeasureOptions {
  attempts?: number
  attemptTimeoutMs?: number
  /** Minimum spacing between beacon attempts. Ignored by the TCP-connect fallback. */
  attemptSpacingMs?: number
  signal?: AbortSignal
}

function median(values: number[]): number | undefined {
  if (!values.length) {
    return undefined
  }
  const sorted = [...values].sort((a, b) => a - b)
  return sorted[Math.floor(sorted.length / 2)]
}

function splitHostPort(hostPort: string): { host: string; port: number } {
  const idx = hostPort.lastIndexOf(':')
  if (idx === -1) {
    throw new Error(`Invalid host:port value: ${hostPort}`)
  }
  let host = hostPort.slice(0, idx)
  // A bracketed IPv6 literal ("[::1]:20000") carries the brackets only to delimit the address
  // from the port; dns.lookup/net.connect want the bare address.
  if (host.startsWith('[') && host.endsWith(']')) {
    host = host.slice(1, -1)
  }
  const port = Number(hostPort.slice(idx + 1))
  if (!Number.isInteger(port) || port < 1 || port > 65535) {
    throw new Error(`Invalid port: ${hostPort}`)
  }
  return { host, port }
}

/**
 * Measures the median round-trip time to a UDP ping beacon across several attempts, spaced apart
 * to respect the beacon's per-sender rate limit.
 */
export async function measureBeaconMedianRtt(
  beaconHostPort: string,
  options: MeasureOptions = {},
  onMajority?: (rttMs: number) => void,
): Promise<number | undefined> {
  const {
    attempts = BEACON_PING_ATTEMPTS,
    attemptTimeoutMs = ATTEMPT_TIMEOUT_MS,
    attemptSpacingMs = BEACON_ATTEMPT_SPACING_MS,
    signal,
  } = options
  const { host, port } = splitHostPort(beaconHostPort)
  const { address, family } = await lookup(host)
  // The DNS lookup itself is uncancellable, so re-check on the far side of it: a caller that
  // aborted mid-lookup must not have a socket created (and traffic sent) on its behalf after the
  // fact.
  if (signal?.aborted) {
    return undefined
  }

  const socket = dgram.createSocket(family === 6 ? 'udp6' : 'udp4')
  // A send to an unreachable beacon can surface as an async socket error (e.g. ECONNREFUSED from
  // an ICMP port-unreachable reply) rather than simply going unanswered. Left unhandled, an
  // 'error' event on an EventEmitter throws; treating it as informational keeps the affected
  // attempt as a plain timeout instead of crashing the process.
  socket.on('error', () => {})

  try {
    await new Promise<void>((resolve, reject) => {
      socket.once('error', reject)
      socket.bind(() => {
        socket.off('error', reject)
        resolve()
      })
    })

    if (signal?.aborted || attempts <= 0) return undefined
    // Space sends independently of replies. A lost datagram must not delay every later sample
    // until after the TCP fallback has won. Each nonce counts once, even if echoes are reordered.
    return await new Promise<number | undefined>(resolve => {
      const pending = new Map<bigint, number>()
      const results: number[] = []
      let timer: NodeJS.Timeout
      let sent = 0
      let lastNonce: bigint | undefined
      const finish = () => {
        clearTimeout(timer)
        socket.off('message', onMessage)
        signal?.removeEventListener('abort', finish)
        resolve(median(results))
      }
      const onMessage = (msg: Buffer) => {
        if (msg.length !== 8) return
        const nonce = msg.readBigUInt64LE()
        const start = pending.get(nonce)
        if (start === undefined) return
        pending.delete(nonce)
        const elapsed = monotonicNow() - start
        if (elapsed > attemptTimeoutMs) return
        results.push(elapsed)
        if (results.length <= attempts / 2) return
        // A majority is usable if the last probe is lost. Otherwise wait for its reply so
        // a healthy network still gets the full sample set.
        if (lastNonce !== undefined && !pending.has(lastNonce)) finish()
        else onMajority?.(median(results)!)
      }
      const send = () => {
        const bytes = crypto.randomBytes(8)
        const nonce = bytes.readBigUInt64LE()
        pending.set(nonce, monotonicNow())
        socket.send(bytes, port, address)
        if (++sent < attempts) {
          timer = setTimeout(send, attemptSpacingMs)
        } else {
          lastNonce = nonce
          timer = setTimeout(finish, attemptTimeoutMs)
        }
      }
      socket.on('message', onMessage)
      signal?.addEventListener('abort', finish, { once: true })
      send()
    })
  } finally {
    socket.close()
  }
}

function measureTcpConnectOnce(
  host: string,
  port: number,
  timeoutMillis: number,
  signal?: AbortSignal,
): Promise<number | undefined> {
  const start = monotonicNow()

  return new Promise<number | undefined>(resolve => {
    let settled = false

    const socket = net.connect({ host, port })

    const cleanup = () => {
      clearTimeout(timer)
      socket.off('connect', onConnect)
      socket.off('error', onError)
      signal?.removeEventListener('abort', onAbort)
    }
    const finish = (result: number | undefined) => {
      if (settled) {
        return
      }
      settled = true
      cleanup()
      socket.destroy()
      resolve(result)
    }
    const onConnect = () => finish(monotonicNow() - start)
    const onError = () => finish(undefined)
    const onAbort = () => finish(undefined)

    const timer = setTimeout(() => finish(undefined), timeoutMillis)
    socket.once('connect', onConnect)
    socket.once('error', onError)
    signal?.addEventListener('abort', onAbort)
  })
}

/**
 * Measures the median TCP-connect handshake time to a fallback endpoint across several attempts.
 * Only used to rank regions, so TCP-vs-UDP skew against `measureBeaconMedianRtt` is acceptable.
 */
export async function measureFallbackMedianRtt(
  fallbackHostPort: string,
  options: MeasureOptions = {},
): Promise<number | undefined> {
  const {
    attempts = FALLBACK_PING_ATTEMPTS,
    attemptTimeoutMs = ATTEMPT_TIMEOUT_MS,
    signal,
  } = options
  const { host, port } = splitHostPort(fallbackHostPort)

  const results: number[] = []
  for (let i = 0; i < attempts; i++) {
    if (signal?.aborted) {
      break
    }
    const rtt = await measureTcpConnectOnce(host, port, attemptTimeoutMs, signal)
    if (rtt !== undefined) {
      results.push(rtt)
    }
  }

  return median(results)
}

/**
 * Prefer a UDP median. After one timeout, use a majority of replies if available, or start
 * measuring TCP in parallel. The first successful measurement wins and cancels the other.
 */
export async function measureRegionLatency(
  region: GameServerRegion,
  options: MeasureOptions = {},
): Promise<RegionLatency | undefined> {
  const { attemptTimeoutMs = ATTEMPT_TIMEOUT_MS, signal } = options
  if (signal?.aborted) return undefined

  const controller = new AbortController()
  const raceOptions = { ...options, signal: controller.signal }
  let partialMedian: number | undefined
  const result = (source: RegionLatency['source'], rttMs: number): RegionLatency => ({
    regionId: region.id,
    rttMs,
    source,
    measuredAt: Date.now(),
  })
  const measure = async (source: RegionLatency['source']) => {
    try {
      let rtt: number | undefined
      if (source === 'beacon') {
        rtt = await measureBeaconMedianRtt(region.beacon, raceOptions, median => {
          partialMedian = median
        })
      } else {
        await delay(attemptTimeoutMs, undefined, { signal: controller.signal })
        if (partialMedian !== undefined) return result('beacon', partialMedian)
        rtt = await measureFallbackMedianRtt(region.fallback, raceOptions)
      }
      return rtt === undefined ? undefined : result(source, rtt)
    } catch (err: any) {
      if (!controller.signal.aborted) {
        console.error(`${source} measurement failed for region [${region.id}]: ${err.stack ?? err}`)
      }
      return undefined
    }
  }

  // DNS lookup cannot be cancelled. Settle immediately on abort even if a lookup is pending.
  const aborted = Promise.withResolvers<undefined>()
  const onAbort = () => {
    aborted.resolve(undefined)
    controller.abort()
  }
  signal?.addEventListener('abort', onAbort, { once: true })
  try {
    const beacon = measure('beacon')
    const fallback = measure('fallback')
    // A failed measurement defers to the other path, including when both fail.
    return await Promise.race([
      beacon.then(value => value ?? fallback),
      fallback.then(value => value ?? beacon),
      aborted.promise,
    ])
  } finally {
    signal?.removeEventListener('abort', onAbort)
    controller.abort()
  }
}
