import { fireEvent, render, waitFor } from '@testing-library/react'
import i18next from 'i18next'
import { domMax, LazyMotion } from 'motion/react'
import { act, createRef } from 'react'
import { initReactI18next } from 'react-i18next'
import { beforeAll, expect, test, vi } from 'vitest'
import { GameType } from '../../../common/games/game-type'
import { makeSbMapId, Tileset } from '../../../common/maps'
import { GameSetupForm, GameSetupFormHandle } from './game-setup-form'

vi.mock('../../redux-hooks', () => ({
  useAppDispatch: () => vi.fn(),
  useAppSelector: (select: any) =>
    select({
      maps: {
        byId: new Map([
          [
            'map',
            {
              name: 'Test map',
              mapData: { slots: 8, width: 128, height: 128, tileset: Tileset.Badlands },
            },
          ],
        ]),
      },
    }),
}))
vi.mock('../../maps/map-thumbnail', () => ({ ReduxMapThumbnail: () => null }))
vi.mock('../warp-field', () => ({ warpFieldDescription: () => '', WarpFieldFixesInfo: () => null }))
vi.mock('./enhancement-options', () => ({ EnhancementOptions: () => null }))

beforeAll(async () => {
  await i18next.use(initReactI18next).init({ lng: 'en', resources: {} })
})

function renderSetup(gameType = GameType.TeamMelee, gameSubType = 3, disabled = false) {
  const ref = createRef<GameSetupFormHandle>()
  const onSubmit = vi.fn()
  const view = render(
    <LazyMotion features={domMax}>
      <GameSetupForm
        ref={ref}
        model={{
          mapId: makeSbMapId('map'),
          gameType,
          gameSubType,
          allowObservers: true,
          useLegacyLimits: false,
          starcraftCompatibleReplays: false,
          lockedAlliances: false,
        }}
        disabled={disabled}
        onChangeMap={vi.fn()}
        onSubmit={onSubmit}
      />
    </LazyMotion>,
  )
  return { ...view, onSubmit, ref }
}

test('the host can select individual bases with allies and change the team split', async () => {
  const { getByRole, onSubmit, ref } = renderSetup()
  expect(getByRole('button', { name: 'Shared base' }).getAttribute('aria-pressed')).toBe('true')
  fireEvent.click(getByRole('button', { name: 'Separate bases (2 teams)' }))
  expect(getByRole('button', { name: '4v4' }).getAttribute('aria-pressed')).toBe('true')
  fireEvent.click(getByRole('button', { name: '3v5' }))
  await act(async () => {
    ref.current!.submit()
  })
  await waitFor(() =>
    expect(onSubmit).toHaveBeenCalledWith(
      expect.objectContaining({
        gameType: GameType.TopVsBottom,
        gameSubType: 3,
        lockedAlliances: true,
      }),
    ),
  )
})

test('switching back to a shared base uses team count instead of the top team size', async () => {
  const { getByRole, onSubmit, ref } = renderSetup(GameType.TopVsBottom, 6)
  fireEvent.click(getByRole('button', { name: 'Shared base' }))
  expect(getByRole('button', { name: '2 teams' }).getAttribute('aria-pressed')).toBe('true')
  fireEvent.click(getByRole('button', { name: '4 teams' }))
  await act(async () => {
    ref.current!.submit()
  })
  await waitFor(() =>
    expect(onSubmit).toHaveBeenCalledWith(
      expect.objectContaining({
        gameType: GameType.TeamMelee,
        gameSubType: 4,
      }),
    ),
  )
})

test('other game modes do not show the base selector', () => {
  const { queryByText } = renderSetup(GameType.TeamFreeForAll)
  expect(queryByText('Starting bases')).toBeNull()
})
