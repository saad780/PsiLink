import { setImmediate } from 'node:timers/promises'
import { NydusServer } from 'nydus'
import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest'
import { ClientChallenge } from '../../../common/users/client-proof'
import { SbUser } from '../../../common/users/sb-user'
import { makeSbUserId } from '../../../common/users/sb-user-id'
import { UserErrorCode } from '../../../common/users/user-network'
import { SiteConnectionEvent, siteConnectionPath } from '../../../common/websockets'
import log from '../logging/logger'
import { SessionReleaseCatalog, SessionReleaseKey } from '../netcode-v2/session-release-catalog'
import { Redis } from '../redis/redis'
import { FakeClock, StopCriteria } from '../time/testing/fake-clock'
import { ClientAttestation } from '../users/client-attestation'
import { MachineSupportRegistry } from '../users/machine-support-registry'
import { TestClientKey, testReportBody } from '../users/testing/client-proofs'
import { DesktopConnections } from './desktop-connections'
import { RequestSessionLookup } from './session-lookup'
import { SocketAdmission } from './socket-admission'
import { ClientSocketsManager, UserSocketsManager } from './socket-groups'
import { createFakeNydusServer, InspectableNydusClient, NydusConnector } from './testing/websockets'

vi.mock('../logging/logger', () => ({ default: { info: vi.fn(), error: vi.fn() } }))

const user = { id: makeSbUserId(1), name: 'one' } as SbUser
const verificationFailure = expect.objectContaining({
  status: 403,
  payload: expect.objectContaining({ code: UserErrorCode.ClientVerificationFailed }),
})
const key = new TestClientKey()

const claim = vi.fn(async () => 1)
let keys: SessionReleaseKey[]
let nydus: NydusServer
let sessionLookup: RequestSessionLookup
let connector: NydusConnector
let clock: FakeClock
let admission: SocketAdmission
let machineSupport: MachineSupportRegistry
let clientSockets: ClientSocketsManager
let userSockets: UserSocketsManager

function connect(clientId = 'client', sessionId?: string) {
  const client = connector.connectClient(user, clientId, 'electron', false, sessionId)
  vi.spyOn(client, 'close').mockImplementation(() => {
    client.emit('close', 'SERVER_CLOSE')
  })
  return client
}

function connectionEvents(client: InspectableNydusClient): SiteConnectionEvent[] {
  return vi
    .mocked(client.publish)
    .mock.calls.filter(([path]) => path === siteConnectionPath(client.id))
    .map(([, event]) => event)
}

function challengeFor(client: InspectableNydusClient): ClientChallenge | undefined {
  const event = connectionEvents(client).find(e => e.type === 'challenge')
  return event?.type === 'challenge' ? event.challenge : undefined
}

/** Whether the client was told it's admitted before it got any of its groups' updates. */
function toldAdmittedFirst(client: InspectableNydusClient) {
  const paths = vi.mocked(client.publish).mock.calls.map(([path]) => path)
  const admitted = vi
    .mocked(client.publish)
    .mock.calls.findIndex(
      ([path, event]) => path === siteConnectionPath(client.id) && event.type === 'admitted',
    )
  const firstGroupUpdate = paths.findIndex(path => path !== siteConnectionPath(client.id))
  return admitted !== -1 && firstGroupUpdate > admitted
}

const refused = { type: 'refused', reason: 'clientVerification' }

function sessionIdOf(client: InspectableNydusClient) {
  return sessionLookup.fromSocket(client)!.sessionId
}

function answer(client: InspectableNydusClient, withProof = true, body?: Buffer) {
  const challenge = challengeFor(client)!
  admission.attest(user.id, sessionIdOf(client), {
    attemptId: challenge.attemptId,
    proof: withProof ? key.sign(challenge.nonce, challenge.requestHash, body) : undefined,
  })
}

function isSupported(clientId = 'client') {
  return machineSupport.isSupported(user.id, clientId)
}

function isAdmitted() {
  return !!clientSockets.getById(user.id, 'client') && !!userSockets.getById(user.id)
}

beforeEach(() => {
  vi.stubEnv('SB_JWT_SECRET', 'socket-admission-test-secret')
  vi.stubEnv('SB_REQUIRE_CLIENT_ATTESTATION', undefined)
  vi.stubEnv('RALLYROOM_PRIVATE', undefined)
  claim.mockReset()
  keys = [key.releaseKey]
  nydus = createFakeNydusServer()
  sessionLookup = new RequestSessionLookup()
  connector = new NydusConnector(nydus, sessionLookup)
  clock = new FakeClock()
  clock.autoRunTimeouts = false
  machineSupport = new MachineSupportRegistry()
  admission = new SocketAdmission(
    nydus,
    sessionLookup,
    new ClientAttestation({ getClientKeys: () => keys } as unknown as SessionReleaseCatalog),
    machineSupport,
    clock,
    new DesktopConnections({ client: { eval: claim } } as unknown as Redis),
  )
  clientSockets = new ClientSocketsManager(nydus, sessionLookup, admission)
  userSockets = new UserSocketsManager(nydus, sessionLookup, async () => {}, admission)
})

afterEach(() => {
  vi.unstubAllEnvs()
  vi.mocked(log.info).mockClear()
})

function loggedOutcomes() {
  return vi
    .mocked(log.info)
    .mock.calls.filter(([, msg]) => msg === 'app socket not verified')
    .map(([fields]) => (fields as { outcome: string }).outcome)
}

describe('private desktop connections', () => {
  beforeEach(() => {
    vi.stubEnv('RALLYROOM_PRIVATE', 'true')
    keys = []
  })

  test('serializes concurrent sign-ins and replaces only the previous desktop', async () => {
    const browser = connector.connectClient(user, 'browser', 'web')
    const dev = connector.connectClient(user, 'dev', 'electron', true)
    const other = connector.connectClient({ ...user, id: makeSbUserId(2) }, 'other')
    const first = connect('a')
    const second = connect('b')
    const last = connect('c')
    await setImmediate()
    expect(claim).toHaveBeenCalledTimes(4)
    expect(claim).toHaveBeenLastCalledWith(expect.any(String), {
      keys: [
        `sessions:1:${sessionIdOf(last)}`,
        `sessions:1:${sessionIdOf(second)}`,
        'user-sessions:1',
      ],
      arguments: [sessionIdOf(second)],
    })
    for (const old of [first, second]) {
      expect(connectionEvents(old)).toEqual([{ type: 'admitted' }, { type: 'sessionReplaced' }])
      expect(old.close).toHaveBeenCalledOnce()
    }
    expect(clientSockets.getById(user.id, 'a')).toBeUndefined()
    expect(clientSockets.getById(user.id, 'b')).toBeUndefined()
    for (const current of [browser, dev, other, last]) {
      expect(connectionEvents(current)).toEqual([{ type: 'admitted' }])
      expect(clientSockets.getCurrentClient(current)).toBeDefined()
    }
  })

  test('another window using the same login replaces the old socket without deleting that login', async () => {
    const first = connect('a')
    await setImmediate()
    const sessionId = sessionIdOf(first)
    const next = connect('b', sessionId)
    await setImmediate()
    expect(claim).toHaveBeenLastCalledWith(expect.any(String), {
      keys: [`sessions:1:${sessionId}`, `sessions:1:${sessionId}`, 'user-sessions:1'],
      arguments: [sessionId],
    })
    expect(connectionEvents(first).at(-1)).toEqual({ type: 'sessionReplaced' })
    expect(connectionEvents(next)).toEqual([{ type: 'admitted' }])
  })

  test('a slow socket close cannot hold gameplay activity or delete its replacement', async () => {
    const old = connect()
    await setImmediate()
    const close = vi.fn()
    clientSockets.getCurrentClient(old)!.on('close', close)
    vi.mocked(old.close).mockImplementation(() => {})
    const next = connect()
    await setImmediate()
    expect(close).toHaveBeenCalledOnce()
    const group = clientSockets.getCurrentClient(next)!
    expect(group.session.sessionId).toBe(sessionIdOf(next))
    old.disconnect()
    expect(close).toHaveBeenCalledOnce()
    expect(clientSockets.getCurrentClient(next)).toBe(group)
  })

  test('reconnecting the same client keeps its subscriptions and login', async () => {
    const old = connect()
    await setImmediate()
    const group = clientSockets.getById(user.id, 'client')!
    const close = vi.fn()
    group.on('close', close)
    const next = connect('client', sessionIdOf(old))
    await setImmediate()
    expect(connectionEvents(old)).toEqual([{ type: 'admitted' }])
    expect(old.close).toHaveBeenCalledOnce()
    expect(toldAdmittedFirst(next)).toBe(true)
    expect(close).not.toHaveBeenCalled()
    expect(clientSockets.getCurrentClient(next)).toBe(group)
    expect(group.sockets.toArray()).toEqual([next])
  })

  test('a revoked session or a failed claim cannot displace the active desktop', async () => {
    const current = connect()
    await setImmediate()
    claim.mockResolvedValueOnce(0).mockRejectedValueOnce(new Error('Redis unavailable'))
    const stale = connect('stale')
    const failed = connect('failed')
    await setImmediate()
    expect(connectionEvents(stale)).toEqual([{ type: 'sessionReplaced' }])
    expect(stale.close).toHaveBeenCalledOnce()
    expect(failed.close).toHaveBeenCalledOnce()
    expect(isAdmitted()).toBe(true)
    expect(current.close).not.toHaveBeenCalled()
    connect('another')
    await setImmediate()
    expect(current.close).toHaveBeenCalledOnce()
  })

  test('requires successful verification before replacing a desktop', async () => {
    keys = [key.releaseKey]
    vi.stubEnv('SB_REQUIRE_CLIENT_ATTESTATION', 'true')
    const current = connect()
    answer(current)
    await setImmediate()
    const failed = connect('failed')
    expect(() => answer(failed, false)).toThrow()
    const valid = connect('valid')
    await setImmediate()
    expect(current.close).not.toHaveBeenCalled()
    expect(claim).toHaveBeenCalledOnce()
    answer(valid)
    await setImmediate()
    expect(current.close).toHaveBeenCalledOnce()
    expect(toldAdmittedFirst(valid)).toBe(true)
  })
})

test('without client keys, app sockets are admitted without a challenge', () => {
  keys = []
  const client = connect()
  expect(isAdmitted()).toBe(true)
  expect(connectionEvents(client)).toEqual([{ type: 'admitted' }])
  expect(toldAdmittedFirst(client)).toBe(true)
  expect(isSupported()).toBe(true)
})

describe.each(['observe', 'required'])('machine support while attestation is %s', mode => {
  beforeEach(() => {
    vi.stubEnv('SB_REQUIRE_CLIENT_ATTESTATION', mode === 'required' ? 'true' : undefined)
  })

  test('clients count as supported until their proof arrives', () => {
    connect()
    expect(isSupported()).toBe(true)
  })

  test('a valid proof reporting an unsupported machine is recorded but still admitted', () => {
    const client = connect()
    expect(() => answer(client, true, testReportBody(1))).not.toThrow()
    expect(isAdmitted()).toBe(true)
    expect(client.close).not.toHaveBeenCalled()
    expect(isSupported()).toBe(false)
    expect(isSupported('other')).toBe(true)
  })

  test.each([
    ['version 1', undefined],
    ['version 3', testReportBody(0)],
  ])('a valid %s proof reporting a supported machine is recorded as supported', (_, body) => {
    answer(connect(), true, body)
    expect(isSupported()).toBe(true)
  })

  test('the status is forgotten when the client disconnects', () => {
    const client = connect()
    answer(client, true, testReportBody(1))
    client.disconnect()
    expect(isSupported()).toBe(true)
  })

  test("a reconnected client's status outlives its old connection", () => {
    const old = connect()
    answer(old, true, testReportBody(0))
    const reconnected = connect()
    answer(reconnected, true, testReportBody(1))
    old.disconnect()
    expect(isSupported()).toBe(false)
    reconnected.disconnect()
    expect(isSupported()).toBe(true)
  })

  test("an old connection's status is forgotten once it closes", () => {
    const old = connect()
    answer(old, true, testReportBody(1))
    const reconnected = connect()
    answer(reconnected, true, testReportBody(0))
    expect(isSupported()).toBe(false)
    old.disconnect()
    expect(isSupported()).toBe(true)
  })
})

describe('observing', () => {
  test('app sockets are admitted immediately but still challenged', () => {
    const client = connect()
    expect(isAdmitted()).toBe(true)
    expect(connectionEvents(client)).toEqual([
      { type: 'challenge', challenge: expect.any(Object) },
      { type: 'admitted' },
    ])
    expect(toldAdmittedFirst(client)).toBe(true)
    expect(() => answer(client)).not.toThrow()
  })

  test('an invalid proof records no machine support status', () => {
    const client = connect()
    const challenge = challengeFor(client)!
    const proof = new TestClientKey().sign(
      challenge.nonce,
      challenge.requestHash,
      testReportBody(1),
    )
    admission.attest(user.id, sessionIdOf(client), { attemptId: challenge.attemptId, proof })
    expect(isSupported()).toBe(true)
  })

  test('missing proofs are recorded without refusing anything', () => {
    const client = connect()
    expect(() => answer(client, false)).not.toThrow()
    expect(client.close).not.toHaveBeenCalled()
    expect(isAdmitted()).toBe(true)
  })

  test('unverified sockets are logged with their user, client, and app version', async () => {
    const client = connect()
    client.conn.request.headers['user-agent'] = 'Mozilla/5.0 ShieldBattery/12.3.6 Electron/44.9.3'
    await clock.runTimeoutsUntil({ criteria: StopCriteria.EmptyQueue })
    expect(log.info).toHaveBeenCalledWith(
      {
        userId: user.id,
        clientId: 'client',
        mode: 'observe',
        outcome: 'expired',
        appVersion: '12.3.6',
        socketAgeMs: expect.any(Number),
      },
      'app socket not verified',
    )
  })

  test('each unverified outcome is logged, and valid ones are not', () => {
    answer(connect('valid'))
    answer(connect('missing'), false)
    connect('abandoned').disconnect()
    expect(loggedOutcomes()).toEqual(['missing', 'abandoned'])
  })
})

describe('requiring proofs', () => {
  beforeEach(() => {
    vi.stubEnv('SB_REQUIRE_CLIENT_ATTESTATION', 'true')
  })

  test('app sockets join their groups only after a valid proof', () => {
    const onNewClient = vi.fn()
    clientSockets.on('newClient', onNewClient)
    const client = connect()
    expect(isAdmitted()).toBe(false)
    expect(onNewClient).not.toHaveBeenCalled()

    answer(client)
    expect(isAdmitted()).toBe(true)
    expect(onNewClient).toHaveBeenCalledOnce()
    expect(connectionEvents(client)).toEqual([
      { type: 'challenge', challenge: expect.any(Object) },
      { type: 'admitted' },
    ])
    expect(toldAdmittedFirst(client)).toBe(true)
  })

  test('web sockets and authorized development clients are never challenged', () => {
    const web = connector.connectClient(user, 'web', 'web')
    const development = connector.connectClient(user, 'development', 'electron', true)
    expect(clientSockets.getById(user.id, 'web')).toBeDefined()
    expect(clientSockets.getById(user.id, 'development')).toBeDefined()
    expect(connectionEvents(web)).toEqual([{ type: 'admitted' }])
    expect(connectionEvents(development)).toEqual([{ type: 'admitted' }])
  })

  test('a missing proof closes the socket', () => {
    const client = connect()
    expect(() => answer(client, false)).toThrow(verificationFailure)
    expect(client.close).toHaveBeenCalled()
    expect(connectionEvents(client).at(-1)).toEqual(refused)
    expect(isAdmitted()).toBe(false)
  })

  test('an invalid proof closes the socket', () => {
    const client = connect()
    const challenge = challengeFor(client)!
    const proof = new TestClientKey().sign(
      challenge.nonce,
      challenge.requestHash,
      testReportBody(1),
    )
    expect(() =>
      admission.attest(user.id, sessionIdOf(client), { attemptId: challenge.attemptId, proof }),
    ).toThrow(verificationFailure)
    expect(client.close).toHaveBeenCalled()
    expect(connectionEvents(client).at(-1)).toEqual(refused)
    expect(isSupported()).toBe(true)
  })

  test('outdated builds are told to update', () => {
    const client = connect()
    const challenge = challengeFor(client)!
    const proof = new TestClientKey(99).sign(challenge.nonce, challenge.requestHash)
    expect(() =>
      admission.attest(user.id, sessionIdOf(client), { attemptId: challenge.attemptId, proof }),
    ).toThrow(
      expect.objectContaining({
        status: 403,
        payload: expect.objectContaining({ code: UserErrorCode.ClientUpdateRequired }),
      }),
    )
    expect(client.close).toHaveBeenCalled()
    expect(connectionEvents(client).at(-1)).toEqual({ type: 'refused', reason: 'clientUpdate' })
  })

  test("a proof can't answer a different socket's challenge", () => {
    const first = connect()
    const second = connect('other')
    const firstChallenge = challengeFor(first)!
    const secondChallenge = challengeFor(second)!
    expect(() =>
      admission.attest(user.id, sessionIdOf(second), {
        attemptId: secondChallenge.attemptId,
        proof: key.sign(firstChallenge.nonce, firstChallenge.requestHash),
      }),
    ).toThrow(verificationFailure)
  })

  test('only the session the challenge was sent to can answer it', () => {
    const client = connect()
    const challenge = challengeFor(client)!
    const proof = key.sign(challenge.nonce, challenge.requestHash)
    expect(() =>
      admission.attest(user.id, 'some-other-session', { attemptId: challenge.attemptId, proof }),
    ).toThrow(expect.objectContaining({ status: 400 }))
    expect(() =>
      admission.attest(makeSbUserId(2), sessionIdOf(client), {
        attemptId: challenge.attemptId,
        proof,
      }),
    ).toThrow(expect.objectContaining({ status: 400 }))

    // Neither consumed the challenge
    answer(client)
    expect(isAdmitted()).toBe(true)
  })

  test('each challenge can only be answered once', () => {
    const client = connect()
    answer(client)
    expect(() => answer(client)).toThrow(expect.objectContaining({ status: 400 }))
  })

  test('unanswered challenges expire and close the socket, without refusing the client', async () => {
    const client = connect()
    await clock.runTimeoutsUntil({ criteria: StopCriteria.EmptyQueue })
    expect(client.close).toHaveBeenCalled()
    expect(connectionEvents(client).map(e => e.type)).toEqual(['challenge'])
    expect(() => answer(client)).toThrow(expect.objectContaining({ status: 400 }))
    expect(isAdmitted()).toBe(false)
  })

  test('sockets that disconnect before answering are forgotten', () => {
    const client = connect()
    client.disconnect()
    expect(() => answer(client)).toThrow(expect.objectContaining({ status: 400 }))
    expect(isAdmitted()).toBe(false)
  })
})
