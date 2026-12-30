import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import path from 'node:path'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'

const disableHardwareAcceleration = vi.hoisted(() => vi.fn())
const appendSwitch = vi.hoisted(() => vi.fn())
vi.mock('electron', () => ({ app: { disableHardwareAcceleration, commandLine: { appendSwitch } } }))
vi.mock('electron-is-dev', () => ({ default: false }))
vi.mock('./user-data-path', () => ({ getUserDataPath: () => 'PsiLink' }))
vi.mock('./single-instance', () => ({ default: vi.fn() }))

let root: string

beforeEach(() => {
  vi.resetModules()
  disableHardwareAcceleration.mockClear()
  appendSwitch.mockClear()
  root = mkdtempSync(path.join(tmpdir(), 'unspire-startup-'))
  mkdirSync(path.join(root, 'System32'))
  vi.stubEnv('SystemRoot', root)
})

afterEach(() => {
  vi.unstubAllEnvs()
  rmSync(root, { recursive: true, force: true })
})

test.each(['wineboot.exe', 'winecfg.exe'])(
  'uses software rendering with %s present',
  async name => {
    writeFileSync(path.join(root, 'System32', name), '')
    await import('./startup.js')
    expect(disableHardwareAcceleration).toHaveBeenCalledOnce()
    expect(appendSwitch).toHaveBeenCalledWith('disable-software-rasterizer')
  },
)

test('leaves Windows graphics settings alone', async () => {
  await import('./startup.js')
  expect(disableHardwareAcceleration).not.toHaveBeenCalled()
  expect(appendSwitch).not.toHaveBeenCalled()
})
