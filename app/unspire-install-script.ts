import { UNSPIRE_UPDATED_FLAG } from '../common/unspire-update'

/**
 * A command script that runs `installer` silently once PsiLink has closed, then starts `exe` again
 * with `args` so a shortcut's options carry over. Only a connected window requests reconnection.
 * Batch files expand `%`, so it is doubled. An argument
 * holding a quote can't be passed through and is left out.
 */
export function installScript(
  installer: string,
  exe: string,
  args: readonly string[],
  reconnect = true,
) {
  const quote = (s: string) => '"' + s.replace(/%/g, '%%') + '"'
  const relaunch = [
    exe,
    ...args.filter(a => a !== UNSPIRE_UPDATED_FLAG && !a.includes('"')),
    ...(reconnect ? [UNSPIRE_UPDATED_FLAG] : []),
  ]
  return [
    '@echo off',
    `start "" /wait ${quote(installer)} --updated /S`,
    `start "" ${relaunch.map(quote).join(' ')}`,
    '',
  ].join('\r\n')
}
