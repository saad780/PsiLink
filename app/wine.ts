import { existsSync } from 'node:fs'
import path from 'node:path'

/**
 * Programs Wine places stand-in files for in every prefix's system32 (Proton's included), and that
 * no Windows install has.
 */
const WINE_PROGRAMS = ['wineboot.exe', 'winecfg.exe']

let wineCheck: boolean | undefined

/** Electron must choose its graphics backend synchronously before the ready event. */
export function isRunningUnderWine(): boolean {
  const system32 = path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32')
  wineCheck ??= WINE_PROGRAMS.some(program => existsSync(path.join(system32, program)))
  return wineCheck
}
