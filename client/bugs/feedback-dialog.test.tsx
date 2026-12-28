import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import i18next from 'i18next'
import { LazyMotion } from 'motion/react'
import { NydusClient } from 'nydus-client'
import { initReactI18next } from 'react-i18next'
import { Provider } from 'react-redux'
import { afterEach, beforeAll, expect, test, vi } from 'vitest'
import { MAX_FEEDBACK_LENGTH } from '../../common/bugs'
import { TypedIpcRenderer } from '../../common/ipc'
import registerGameHandlers from '../active-game/socket-handlers'
import createStore from '../create-store'
import { ConnectedDialogOverlay } from '../dialogs/connected-dialog-overlay'
import { DialogType } from '../dialogs/dialog-type'
import { registerDispatch } from '../dispatch-registry'
import { RallyHome } from '../home/rally-home'
import { KeyListenerBoundary } from '../keyboard/key-listener'
import { domMax } from '../motion-features'
import * as network from '../network/fetch'

vi.mock('../auth/auth-utils', async importOriginal => ({
  ...(await importOriginal<typeof import('../auth/auth-utils')>()),
  useSelfUser: () => ({ name: 'Player' }),
}))

beforeAll(async () => {
  await i18next.use(initReactI18next).init({ lng: 'en', resources: {} })
})

afterEach(() => {
  vi.restoreAllMocks()
})

function renderHome() {
  const store = createStore()
  registerDispatch(store.dispatch)
  render(
    <Provider store={store}>
      <KeyListenerBoundary>
        <LazyMotion features={domMax}>
          <RallyHome />
          <ConnectedDialogOverlay />
        </LazyMotion>
      </KeyListenerBoundary>
    </Provider>,
  )
  return store
}

test('Home feedback retries through the connected game server without collecting logs', async () => {
  const invoke = vi.spyOn(TypedIpcRenderer.prototype, 'invoke')
  const post = vi
    .spyOn(network, 'fetchJson')
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValue(undefined)
  const store = renderHome()
  fireEvent.click(screen.getByRole('button', { name: 'Feedback' }))
  const input = await screen.findByRole('textbox')
  expect(screen.getByText(/posting as Player/).textContent).toContain(
    'Anyone with the feedback page link can see your in-game name, message and app version',
  )
  const send = screen.getByRole('button', { name: 'Send feedback' })
  expect(input.getAttribute('maxlength')).toBe(String(MAX_FEEDBACK_LENGTH))
  fireEvent.change(input, { target: { value: '  ' } })
  expect(send.hasAttribute('disabled')).toBe(true)
  fireEvent.change(input, { target: { value: '  Idle workers on ultrawide  ' } })
  fireEvent.click(send)
  expect((await screen.findByRole('alert')).textContent).toContain('Please try again')
  expect((input as HTMLTextAreaElement).value).toContain('Idle workers on ultrawide')
  fireEvent.click(send)
  await waitFor(() => expect(store.getState().dialog.history).toHaveLength(0))
  expect(post).toHaveBeenCalledTimes(2)
  for (const [url, options] of post.mock.calls) {
    expect(url).toBe('/api/1/feedback')
    expect(options?.method).toBe('POST')
    expect(JSON.parse(String(options?.body))).toEqual({
      message: 'Idle workers on ultrawide',
      appVersion: import.meta.env.SB_VERSION,
    })
  }
  expect(invoke).not.toHaveBeenCalled()
})

test('F10 opens the same form and repeated requests preserve the draft', async () => {
  const store = renderHome()
  const ipcRenderer = new TypedIpcRenderer()
  const on = vi.spyOn(ipcRenderer, 'on').mockReturnThis()
  registerGameHandlers({
    ipcRenderer,
    siteSocket: { registerRoute: vi.fn() } as unknown as NydusClient,
  })
  const open = on.mock.calls.find(
    ([channel]) => channel === 'activeGameOpenFeedback',
  )![1] as () => void
  act(() => open())
  const input = await screen.findByRole('textbox')
  fireEvent.change(input, { target: { value: 'My draft' } })
  act(() => open())
  expect(store.getState().dialog.history).toMatchObject([{ type: DialogType.Feedback }])
  expect((screen.getByRole('textbox') as HTMLTextAreaElement).value).toBe('My draft')
})
