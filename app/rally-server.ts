import { BlockList, isIPv4 } from 'node:net'
import { Readable } from 'node:stream'
import type { ReadableStream as WebReadableStream } from 'node:stream/web'

/** Only the direct HTTPS endpoint can become an account origin or game route. */
export function serverOrigin(input: string) {
  const match = /^(\d{1,3}(?:\.\d{1,3}){3})(?::([1-9]\d{0,4}))?$/.exec(input.trim())
  if (!match || !isIPv4(match[1]) || Number(match[2] ?? 443) > 65535) return undefined
  return new URL('https://' + match[0]).origin
}

/** The picker displays, copies and saves the normalized name, even when it hides a port. */
export function serverAddress(input: string) {
  const origin = serverOrigin(input)
  if (origin) return new URL(origin).host

  const name = input.trim()
  if (
    name.length <= 253 &&
    /^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/i.test(name)
  ) {
    return name.toLowerCase()
  }
  return undefined
}

// A remote directory cannot choose a local service on the player's machine or network.
// Players can still enter LAN addresses directly.
const nonPublic = new BlockList()
nonPublic.addSubnet('0.0.0.0', 8)
nonPublic.addSubnet('10.0.0.0', 8)
nonPublic.addSubnet('100.64.0.0', 10)
nonPublic.addSubnet('127.0.0.0', 8)
nonPublic.addSubnet('169.254.0.0', 16)
nonPublic.addSubnet('172.16.0.0', 12)
nonPublic.addSubnet('192.168.0.0', 16)
nonPublic.addSubnet('198.18.0.0', 15)
nonPublic.addSubnet('224.0.0.0', 3)

/** Discover only the endpoint. The game server still has to pass its own TLS and protocol checks. */
export async function resolveServerOrigin(
  input: string,
  request: (url: string, options: RequestInit) => Promise<Response>,
) {
  const direct = serverOrigin(input)
  if (direct) return direct
  const name = serverAddress(input)
  if (!name) return undefined

  const reply = await request(`https://${name}/.well-known/psilink`, {
    credentials: 'omit',
    redirect: 'error',
    cache: 'no-store',
    signal: AbortSignal.timeout(5000),
  })
  if (reply.status !== 200 || !reply.body) {
    await reply.body?.cancel()
    return undefined
  }

  // One ASCII IPv4 address and optional port, with room for a trailing newline.
  let value = ''
  for await (const chunk of Readable.fromWeb(reply.body as WebReadableStream<Uint8Array>)) {
    if (value.length + chunk.length > 64) return undefined
    value += chunk.toString('latin1')
  }
  const origin = serverOrigin(value)
  return origin && !nonPublic.check(new URL(origin).hostname) ? origin : undefined
}

/** Mirror an explicit local launcher rule for this one server. The HTTPS origin and pin
 * stay the same. Never forward wildcard mappings, hostnames or rules from game data. */
export function privateGameRoute(origin: string | undefined, rules: string) {
  if (!origin) return undefined
  for (const rule of rules.split(',')) {
    const match = /^MAP\s+([\d.]+:\d+)\s+([\d.]+):(\d+)$/i.exec(rule.trim())
    if (!match || serverOrigin(match[1]) !== origin) continue
    const [, source, host, port] = match
    if (
      source.endsWith(':' + port) &&
      isIPv4(host) &&
      /^(?:10\.|192\.168\.|172\.(?:1[6-9]|2\d|3[01])\.)/.test(host)
    ) {
      return host
    }
  }
  return undefined
}
