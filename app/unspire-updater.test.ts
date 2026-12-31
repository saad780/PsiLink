import type { Session } from 'electron'
import { createHash } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { mkdtemp, readdir, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import { ManualUpdateChecks, UnspireUpdater } from './unspire-updater'

const { spawn, readManifest } = vi.hoisted(() => ({ spawn: vi.fn(), readManifest: vi.fn() }))
vi.mock('node:child_process', () => ({ spawn }))
vi.mock('electron', () => ({ app: { getPath: () => temp, getVersion: () => '1.0.0' } }))
vi.mock('./logger', () => ({ default: { info: vi.fn(), warning: vi.fn(), error: vi.fn() } }))
vi.mock('./unspire-update-manifest', async importOriginal => ({
  ...(await importOriginal<typeof import('./unspire-update-manifest')>()),
  readUpdateManifest: readManifest,
}))

let temp: string
const bytes = 'installer'
const release = {
  version: '1.0.1',
  file: 'Unspire-setup-1.0.1.exe',
  size: bytes.length,
  sha512: createHash('sha512').update(bytes).digest('base64'),
  required: false,
}
const fetch = vi.fn<typeof globalThis.fetch>()
const inGame = vi.fn(() => false)
const quit = vi.fn()
const publish = vi.fn()
let updater: UnspireUpdater

beforeEach(async () => {
  temp = await mkdtemp(path.join(tmpdir(), 'psilink-update-'))
  updater = new UnspireUpdater({
    session: { fetch } as unknown as Session,
    origin: 'https://example.test',
    inGame,
    publish,
    quit,
  })
  fetch.mockResolvedValueOnce(new Response('manifest'))
  readManifest.mockReturnValue(release)
  await updater.check()
})

afterEach(async () => {
  vi.useRealTimers()
  vi.resetAllMocks()
  await rm(temp, { recursive: true, force: true })
})

test('manual checks share the active poll and are rate limited even after failure', async () => {
  vi.useFakeTimers({ toFake: ['performance'] })
  const checks = new ManualUpdateChecks()
  const pending = Promise.withResolvers<Response>()
  fetch.mockReturnValueOnce(pending.promise)
  const poll = updater.check()
  const request = checks.request(updater)
  expect(await checks.request(updater)).toEqual({ status: 'limited', retryAfterMs: 60_000 })
  pending.reject(new Error('offline'))
  expect(await poll).toBe('failed')
  expect(await request).toEqual({ status: 'failed', retryAfterMs: 60_000 })
  vi.advanceTimersByTime(59_999)
  expect(await checks.request(updater)).toEqual({ status: 'limited', retryAfterMs: 1 })
  expect(fetch).toHaveBeenCalledTimes(2)
  vi.advanceTimersByTime(1)
  fetch.mockResolvedValueOnce(new Response('manifest'))
  expect(await checks.request(updater)).toEqual({ status: 'available', retryAfterMs: 60_000 })
  expect(fetch).toHaveBeenCalledTimes(3)
  expect(spawn).not.toHaveBeenCalled()
})

test('a manual check covers a scheduled poll without disabling later automatic checks', async () => {
  vi.useFakeTimers()
  updater.start()
  fetch.mockResolvedValueOnce(new Response('manifest'))
  await new ManualUpdateChecks().request(updater)
  await vi.advanceTimersByTimeAsync(5000)
  expect(fetch).toHaveBeenCalledTimes(2)
  fetch.mockResolvedValueOnce(new Response('manifest'))
  await vi.advanceTimersByTimeAsync(30 * 60 * 1000)
  expect(fetch).toHaveBeenCalledTimes(3)
})

test('only a verified release can report that the client is current', async () => {
  fetch.mockResolvedValueOnce(new Response('', { status: 404 }))
  expect(await updater.check()).toBe('unavailable')
  fetch.mockResolvedValueOnce(new Response('bad signature'))
  readManifest.mockReturnValueOnce(undefined)
  expect(await updater.check()).toBe('invalid')
  fetch.mockResolvedValueOnce(new Response('manifest'))
  readManifest.mockReturnValueOnce({ ...release, version: '1.0.0' })
  expect(await updater.check()).toBe('current')
  expect(spawn).not.toHaveBeenCalled()
})

test('aborts a stalled update, cleans up and allows another download', async () => {
  expect(updater.state().phase).toBe('available')
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
  const started = Promise.withResolvers<void>()
  fetch.mockImplementationOnce(
    async () =>
      new Response(
        new ReadableStream({
          start(controller) {
            controller.enqueue(Buffer.from('in'))
            started.resolve()
          },
        }),
      ),
  )
  const install = updater.install()
  await started.promise
  await vi.advanceTimersByTimeAsync(30_001)
  await install
  expect(updater.state().phase).toBe('error')
  expect(await readdir(path.join(temp, 'unspire-update'))).toEqual([])
  expect(quit).not.toHaveBeenCalled()
  vi.useRealTimers()
  fetch.mockResolvedValueOnce(new Response(bytes))
  inGame.mockReturnValueOnce(false).mockReturnValue(true)
  await updater.install()
  expect(updater.state().phase).toBe('available')
  expect(spawn).not.toHaveBeenCalled()
})

test('checks a deferred installer again and ignores duplicate install requests', async () => {
  fetch.mockResolvedValueOnce(new Response(bytes))
  inGame.mockReturnValueOnce(false).mockReturnValue(true)
  await updater.install()
  await writeFile(path.join(temp, 'unspire-update', release.file), 'incorrect')
  inGame.mockReturnValue(false)
  fetch.mockResolvedValueOnce(new Response('', { status: 503 }))
  await Promise.all([updater.install(), updater.install()])
  expect(fetch).toHaveBeenCalledTimes(3)
  expect(spawn).not.toHaveBeenCalled()
  expect(updater.state().phase).toBe('error')
})

test.each(['short', 'incorrect', 'too many bytes'])(
  'discards invalid installer data (%s)',
  async data => {
    fetch.mockResolvedValueOnce(new Response(data))
    await updater.install()
    expect(updater.state().phase).toBe('error')
    expect(await readdir(path.join(temp, 'unspire-update'))).toEqual([])
    expect(spawn).not.toHaveBeenCalled()
  },
)

test('keeps the launcher open on spawn failure and quits only after a successful retry', async () => {
  fetch.mockResolvedValueOnce(new Response(bytes))
  const child = Object.assign(new EventEmitter(), { unref: vi.fn() })
  spawn.mockImplementationOnce(() => {
    queueMicrotask(() => child.emit('error', new Error('could not run setup')))
    return child
  })
  await updater.install()
  expect(quit).not.toHaveBeenCalled()
  expect(updater.state().phase).toBe('error')
  spawn.mockImplementationOnce(() => {
    queueMicrotask(() => child.emit('spawn'))
    return child
  })
  await updater.install()
  expect(child.unref).toHaveBeenCalledOnce()
  expect(quit).toHaveBeenCalledOnce()
})

test('refreshes the prompt after a game ends and honors a newly required release', async () => {
  inGame.mockReturnValue(true)
  await updater.install()
  expect(publish).toHaveBeenLastCalledWith(expect.objectContaining({ inGame: true }))
  inGame.mockReturnValue(false)
  updater.gameStateChanged()
  expect(publish).toHaveBeenLastCalledWith(expect.objectContaining({ inGame: false }))
  readManifest.mockReturnValue({ ...release, required: true })
  fetch.mockResolvedValueOnce(new Response('new manifest'))
  await updater.check()
  expect(updater.state().required).toBe(true)
})

test('stops reading an oversized manifest before parsing it', async () => {
  fetch.mockResolvedValueOnce(new Response('é'.repeat(40_000)))
  await updater.check()
  expect(readManifest).toHaveBeenCalledOnce()
})

test('a late periodic check cannot replace a release being downloaded', async () => {
  const pending = Promise.withResolvers<Response>()
  const download = Promise.withResolvers<Response>()
  fetch.mockReturnValueOnce(pending.promise).mockReturnValueOnce(download.promise)
  const check = updater.check()
  const install = updater.install()
  expect(await updater.check()).toBe('busy')
  readManifest.mockReturnValue({ ...release, version: '1.0.2' })
  pending.resolve(new Response('later release'))
  await check
  expect(updater.state()).toMatchObject({ version: release.version, phase: 'downloading' })
  download.resolve(new Response('', { status: 503 }))
  await install
  expect(updater.state().phase).toBe('error')
})
