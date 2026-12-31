import { createHash } from 'node:crypto'
import { EventEmitter } from 'node:events'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { expect, test, vi } from 'vitest'
import { chooseServer } from './rally-connect'
import { ManualUpdateChecks } from './unspire-updater'

const contents = Object.assign(new EventEmitter(), {
  setWindowOpenHandler: vi.fn(),
  executeJavaScript: vi.fn(async () => {}),
})
const closed = new EventEmitter()
const fetch = vi.fn<typeof globalThis.fetch>()
const { lookup, copy } = vi.hoisted(() => ({
  lookup: vi.fn<typeof globalThis.fetch>(),
  copy: vi.fn(),
}))
const confirm = vi.fn()
const quit = vi.fn()
const spawn = vi.fn()
let directory: string

vi.mock('electron-is-dev', () => ({ default: false }))
vi.mock('electron', () => ({
  app: { getPath: () => directory, getVersion: () => '1.0.0', quit: () => quit() },
  net: { fetch: lookup },
  clipboard: { writeText: copy },
  BrowserWindow: class {
    webContents = contents
    isDestroyed = () => false
    once = closed.once.bind(closed)
    loadURL = vi.fn()
  },
  session: {
    get defaultSession() {
      return { fetch, setCertificateVerifyProc: vi.fn() }
    },
  },
  dialog: { showMessageBox: (...args: unknown[]) => confirm(...args) },
}))
vi.mock('./logger', () => ({ default: { info: vi.fn(), warning: vi.fn(), error: vi.fn() } }))
vi.mock('./rally-trust', () => ({ privateCertificate: async () => undefined }))
vi.mock('node:child_process', () => ({ spawn: (...args: unknown[]) => spawn(...args) }))
vi.mock('./unspire-update-manifest', async importOriginal => ({
  ...(await importOriginal<typeof import('./unspire-update-manifest')>()),
  readUpdateManifest: () => ({
    version: '1.0.1',
    file: 'Unspire-setup-1.0.1.exe',
    size: 9,
    sha512: createHash('sha512').update('installer').digest('base64'),
    required: false,
  }),
}))

test('an update found by name can be installed by address without connecting or polling twice', async () => {
  directory = await mkdtemp(path.join(tmpdir(), 'psilink-picker-'))
  const picker = chooseServer(new ManualUpdateChecks())
  try {
    await vi.waitFor(() => expect(contents.listenerCount('will-navigate')).toBe(1))
    const submit = (address: string) =>
      contents.emit(
        'will-navigate',
        { preventDefault: vi.fn() },
        `https://connect.invalid/?ip=${address}&updates=1`,
      )
    contents.emit(
      'will-navigate',
      { preventDefault: vi.fn() },
      'https://connect.invalid/?ip=Server.Example.com&copy=1',
    )
    await vi.waitFor(() => expect(copy).toHaveBeenCalledWith('server.example.com'))
    expect(lookup).not.toHaveBeenCalled()
    lookup.mockImplementation(async () => new Response('192.0.2.1:15443'))
    fetch
      .mockResolvedValueOnce(new Response('manifest'))
      .mockResolvedValueOnce(new Response('installer'))
    confirm.mockResolvedValueOnce({ response: 1 }).mockResolvedValueOnce({ response: 0 })
    spawn.mockImplementation(() => {
      const child = Object.assign(new EventEmitter(), { unref: vi.fn() })
      queueMicrotask(() => child.emit('spawn'))
      return child
    })

    submit('server.example.com')
    await vi.waitFor(() => expect(confirm).toHaveBeenCalledOnce())
    expect(fetch).toHaveBeenCalledTimes(1)
    expect(spawn).not.toHaveBeenCalled()
    submit('192.0.2.1:15443')
    await vi.waitFor(() => expect(quit).toHaveBeenCalledOnce())
    expect(lookup).toHaveBeenCalledOnce()
    expect(fetch.mock.calls.map(([url]) => url)).toEqual([
      'https://192.0.2.1:15443/updates/update.json',
      'https://192.0.2.1:15443/updates/Unspire-setup-1.0.1.exe',
    ])
    expect(spawn).toHaveBeenCalledOnce()
    const script = await readFile(path.join(directory, 'unspire-update', 'install.cmd'), 'utf8')
    expect(script).not.toContain('--unspire-updated')
    await expect(readFile(path.join(directory, 'servers.json'))).rejects.toMatchObject({
      code: 'ENOENT',
    })
  } finally {
    closed.emit('closed')
    await picker
    await rm(directory, { recursive: true, force: true })
  }
})
