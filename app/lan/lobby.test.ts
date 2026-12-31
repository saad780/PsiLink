import { execFileSync } from 'node:child_process'
import { randomBytes, X509Certificate } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { expect, test, vi } from 'vitest'
import type { GameLaunchConfig } from '../../common/games/game-launch-config'
import type { ActiveGameManager } from '../game/active-game-manager'
import type { MapStore } from '../game/map-store'
import { Lobby } from './lobby'
import { cachedMap, prepareMap } from './map'
import { launchRelay, makeIdentity } from './relay'

// Exercise real WSS connections without advertising anything on the test machine's LAN.
vi.mock('./discovery', async importOriginal => ({
  ...(await importOriginal<typeof import('./discovery')>()),
  adapters: () => [{ address: '127.0.0.1' }],
  onLink: (_: unknown, ip: string) => ip === '127.0.0.1',
}))
vi.mock('./relay', () => ({ makeIdentity: vi.fn(), launchRelay: vi.fn() }))
vi.mock('./map', async importOriginal => ({
  ...(await importOriginal<typeof import('./map')>()),
  cachedMap: vi.fn(),
  readLocalMap: async () => Buffer.from('sample'),
  prepareMap: vi.fn(),
}))

function player() {
  const manager = Object.assign(new EventEmitter(), {
    generateNetcodeV2SessionKeys: () => randomBytes(32).toString('base64'),
    setGameConfig: vi.fn((config: GameLaunchConfig) => config.setup.gameId),
    setNetcodeV2Setup: vi.fn(),
    getStatus: vi.fn(),
    clearGameConfig: vi.fn(),
  })
  return {
    manager,
    deps: {
      version: '12.10.0',
      manager: manager as unknown as ActiveGameManager,
      store: {} as MapStore,
      executable: 'unused',
      changed: vi.fn(),
      ended: vi.fn(),
    },
  }
}

test.each([false, true])(
  'local lobby loads a map, gates launch on readiness and hands out per-seat tokens (cached=%s)',
  exerciseLobby,
)

async function exerciseLobby(cached: boolean) {
  vi.clearAllMocks()
  const dir = mkdtempSync(path.join(tmpdir(), 'unspire-lan-'))
  const host = player(),
    guest = player()
  const a = new Lobby(host.deps, 'Alpha', 'z')
  const b = new Lobby(guest.deps, 'Bravo', 'p')
  const stop = vi.fn()
  try {
    const file = path.join(dir, 'key.pem')
    const cert = execFileSync(
      'openssl',
      [
        'req',
        '-x509',
        '-nodes',
        '-newkey',
        'ec',
        '-pkeyopt',
        'ec_paramgen_curve:P-256',
        '-days',
        '1',
        '-subj',
        '/CN=localhost',
        '-addext',
        'subjectAltName=DNS:localhost',
        '-keyout',
        file,
      ],
      { stdio: ['ignore', 'pipe', 'pipe'] },
    ).toString()
    const der = new X509Certificate(cert).raw.toString('base64')
    vi.mocked(makeIdentity).mockResolvedValue({ cert, der, key: readFileSync(file, 'utf8') })
    const hash = 'a'.repeat(64)
    const map = {
      hash,
      name: 'Test',
      format: 'scm',
      slots: 4,
      width: 128,
      height: 128,
      tileset: 1,
    } as const
    vi.mocked(prepareMap).mockResolvedValue(map)
    vi.mocked(cachedMap).mockResolvedValue(cached ? map : undefined)
    const tokens = ['a'.repeat(150), 'b'.repeat(150)]
    vi.mocked(launchRelay).mockReturnValue({
      info: Promise.resolve({ cert: der, port: 45123, tokens }),
      stop,
    })
    await a.open('test.scm')
    const ip = '127.0.0.1'
    const room = { ...a.advert(ip)!, address: ip, local: ip, seen: Date.now() }
    expect(() => b.join({ ...room, version: '0.0.1' })).toThrow('version')
    b.join(room)
    await vi.waitFor(() => expect(b.state().players[1]?.loaded).toBe(true))
    expect(cachedMap).toHaveBeenCalledWith(guest.deps.store, hash, 'scm')
    expect(vi.mocked(prepareMap).mock.calls.slice(1)).toEqual(
      cached ? [] : [[guest.deps.store, Buffer.from('sample'), 'scm', hash]],
    )
    await a.start()
    expect(launchRelay).not.toHaveBeenCalled()
    b.ready()
    await vi.waitFor(() => expect(a.state().canStart).toBe(true))
    b.race('t')
    await vi.waitFor(() => expect(a.state().canStart).toBe(false))
    expect(b.state().status).toBe('Choose your race and ready up')
    b.ready()
    await vi.waitFor(() => expect(a.state().canStart).toBe(true))
    await a.start()
    expect(a.advert(ip)).toBeUndefined()
    await vi.waitFor(() => expect(guest.manager.setNetcodeV2Setup).toHaveBeenCalledTimes(1))
    const game = host.manager.setGameConfig.mock.calls[0][0].setup
    expect(guest.manager.setGameConfig.mock.calls[0][0].setup).toMatchObject({
      seed: game.seed,
      gameId: game.gameId,
      slots: game.slots,
    })
    expect(game.slots.map(s => s.race)).toEqual(['z', 't'])
    for (const [index, client] of [host, guest].entries()) {
      expect(client.manager.setNetcodeV2Setup.mock.calls[0][1]).toMatchObject({
        token: tokens[index],
        initialBufferTurns: 1,
        homeRelay: { addrs: ['127.0.0.1:45123'] },
      })
      // The manager keeps the game tracked while replacing a crashed launch attempt.
      client.manager.getStatus.mockReturnValueOnce({ state: 'launching' })
      client.manager.emit('gameProcessEnded', game.gameId)
      expect(client.deps.ended).not.toHaveBeenCalled()
      expect(stop).not.toHaveBeenCalled()
      client.manager.emit('gameStatus', { id: game.gameId, state: 'playing' })
    }
    host.manager.emit('gameProcessEnded', game.gameId)
    expect(stop).not.toHaveBeenCalled()
    guest.manager.emit('gameProcessEnded', game.gameId)
    await vi.waitFor(() => expect(stop).toHaveBeenCalledOnce())
  } finally {
    b.close()
    a.close()
    rmSync(dir, { recursive: true, force: true })
  }
}
