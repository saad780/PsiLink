import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import styled, { css, keyframes } from 'styled-components'
import { TypedIpcRenderer } from '../../common/ipc'
import type { UpdateCheckResult } from '../../common/unspire-update'
import { MaterialIcon } from '../icons/material/material-icon'
import { buttonReset } from '../material/button-reset'
import { Tooltip } from '../material/tooltip'
import { labelMedium } from '../styles/typography'
import { SystemBarIconButton } from '../system-bar/system-bar-icon-button'
import { openUpdatePrompt, useUpdateState } from './updater-state'

const ipcRenderer = new TypedIpcRenderer()
const CheckButton = styled.button`
  ${buttonReset};
  ${labelMedium};
  -webkit-app-region: no-drag;
  height: 24px;
  padding-inline: 8px;
  border-radius: 6px;
  color: var(--theme-on-surface-variant);
  white-space: nowrap;
  font-variant-numeric: tabular-nums;

  &:enabled:hover {
    color: var(--theme-on-surface);
    background-color: var(--theme-container-high);
  }
  &:disabled {
    cursor: default;
  }
`

type CheckLabel = Exclude<UpdateCheckResult['status'], 'available' | 'busy'> | 'checking' | 'idle'

function CheckForUpdates() {
  const { t } = useTranslation()
  const [result, setResult] = useState<CheckLabel>('idle')
  const [seconds, setSeconds] = useState(0)
  const [until, setUntil] = useState(0)

  useEffect(() => {
    if (!until) return undefined
    const timer = setInterval(() => {
      const left = Math.ceil((until - performance.now()) / 1000)
      if (left > 0) {
        setSeconds(left)
      } else {
        setUntil(0)
        setSeconds(0)
        setResult('idle')
      }
    }, 1000)
    return () => clearInterval(timer)
  }, [until])

  function check() {
    setResult('checking')
    ipcRenderer
      .invoke('updaterCheck')!
      .then(({ status, retryAfterMs }) => {
        if (status === 'available' || status === 'busy') {
          openUpdatePrompt()
          setResult('idle')
          return
        }
        setResult(status)
        setSeconds(Math.ceil(retryAfterMs / 1000))
        setUntil(performance.now() + retryAfterMs)
      })
      .catch(() => {
        setResult('failed')
        setUntil(performance.now() + 5000)
      })
  }

  const label = {
    checking: t('clientUpdate.check.checking', 'Checking…'),
    current: t('clientUpdate.check.current', 'Up to date'),
    failed: t('clientUpdate.check.failed', 'Check failed'),
    invalid: t('clientUpdate.check.invalid', 'Unverified update'),
    unavailable: t('clientUpdate.check.unavailable', 'No update feed'),
    limited: t('clientUpdate.check.limited', 'Check again'),
    idle: t('clientUpdate.check.idle', 'Check for updates'),
  }
  return (
    <CheckButton type='button' disabled={result !== 'idle'} onClick={check}>
      <span role='status'>{label[result]}</span>
      {seconds > 0 ? t('clientUpdate.check.cooldown', ' · {{seconds}}s', { seconds }) : null}
    </CheckButton>
  )
}

const IndicatorButton = styled(SystemBarIconButton)<{ $error: boolean }>`
  width: 32px;
  color: ${props => (props.$error ? 'var(--theme-error)' : 'var(--theme-amber)')};
`

const Glyph = styled.span`
  position: relative;
  display: inline-flex;
  align-items: center;
  justify-content: center;
`

const pulse = keyframes`
  0%, 100% { opacity: 1; transform: scale(1); }
  50% { opacity: 0.45; transform: scale(0.8); }
`

const Dot = styled.span<{ $error: boolean }>`
  position: absolute;
  top: -1px;
  right: -2px;
  width: 6px;
  height: 6px;

  background-color: ${props => (props.$error ? 'var(--theme-error)' : 'var(--theme-amber)')};
  border-radius: 50%;
  box-shadow: 0 0 0 2px var(--theme-container-lowest, #0e0b17);

  ${props =>
    props.$error
      ? ''
      : css`
          animation: ${pulse} 2.4s ease-in-out infinite;
        `}
`

const Track = styled.span`
  position: absolute;
  left: 1px;
  right: 1px;
  bottom: -4px;
  height: 2px;
  overflow: hidden;

  background-color: var(--theme-container-highest);
  border-radius: 1px;
`

const Fill = styled.span<{ $scale: number }>`
  position: absolute;
  inset: 0;
  background-color: var(--theme-amber);
  transform: scaleX(${props => props.$scale});
  transform-origin: 0% 50%;
  transition: transform 200ms linear;
`

/**
 * A small mark in the system bar while a PsiLink update is waiting, downloading or failed to
 * download. Clicking it opens the update prompt again.
 */
export function UpdateIndicator() {
  const { t } = useTranslation()
  const { phase, version, progress, canCheck } = useUpdateState()
  if (phase === 'none') {
    return canCheck ? <CheckForUpdates /> : null
  }

  const error = phase === 'error'
  const busy = phase === 'downloading' || phase === 'installing'
  let label: string
  switch (phase) {
    case 'downloading':
      label = t('clientUpdate.indicator.downloading', 'Downloading PsiLink {{version}}…', {
        version,
      })
      break
    case 'installing':
      label = t('clientUpdate.indicator.installing', 'Installing PsiLink {{version}}…', {
        version,
      })
      break
    case 'error':
      label = t('clientUpdate.indicator.error', "PsiLink {{version}} didn't download", { version })
      break
    default:
      label = t('clientUpdate.indicator.available', 'PsiLink {{version}} is available', {
        version,
      })
  }
  const scale =
    progress && progress.totalBytes > 0 ? progress.bytesTransferred / progress.totalBytes : 0

  return (
    <Tooltip text={label} position='bottom' tabIndex={-1}>
      <IndicatorButton
        ariaLabel={label}
        testName='update-indicator'
        $error={error}
        icon={
          <Glyph>
            <MaterialIcon icon={error ? 'error' : 'download'} size={18} />
            {busy ? (
              <Track>
                <Fill $scale={phase === 'installing' ? 1 : scale} />
              </Track>
            ) : (
              <Dot $error={error} />
            )}
          </Glyph>
        }
        onClick={openUpdatePrompt}
      />
    </Tooltip>
  )
}
