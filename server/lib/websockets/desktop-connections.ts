import { NydusClient } from 'nydus'
import { singleton } from 'tsyringe'
import { SbUserId } from '../../../common/users/sb-user-id'
import { Redis } from '../redis/redis'
import { sessionKey, userSessionsKey } from '../session/session-keys'
import { SessionInfo } from './session-lookup'

// Authorization precedes socket admission and may be followed by a challenge. A connection
// revoked in that interval must never evict the client that replaced it. Expiring a key in the
// HTTP middleware cannot recreate it after DEL.
const REPLACE_SESSION = `
  if redis.call('EXISTS', KEYS[1]) == 0 then return 0 end
  if KEYS[1] ~= KEYS[2] then
    redis.call('DEL', KEYS[2])
    redis.call('SREM', KEYS[3], ARGV[1])
  end
  return 1
`

/** Serializes handoffs for one account while letting other players connect independently. */
@singleton()
export class DesktopConnections {
  private active = new Map<SbUserId, { session: SessionInfo; socket: NydusClient }>()
  private transitions = new Map<SbUserId, Promise<void>>()

  constructor(private redis: Redis) {}

  async connect(
    socket: NydusClient,
    session: SessionInfo,
    admit: () => void,
    replace: (old: NydusClient) => void,
  ): Promise<void> {
    const { userId, sessionId } = session
    const tail = this.transitions.get(userId) ?? Promise.resolve()
    const next = tail.then(async () => {
      if (socket.readyState !== 'open') return
      const previous = this.active.get(userId)
      const oldId = previous?.session.sessionId ?? sessionId
      const valid = await this.redis.client.eval(REPLACE_SESSION, {
        keys: [sessionKey(userId, sessionId), sessionKey(userId, oldId), userSessionsKey(userId)],
        arguments: [oldId],
      })
      if (valid !== 1) {
        if (socket.readyState === 'open') replace(socket)
        return
      }

      const reconnect = previous?.session.clientId === session.clientId && oldId === sessionId
      if (previous && !reconnect && previous.socket.readyState === 'open') {
        replace(previous.socket)
      }
      if (socket.readyState !== 'open') return
      this.active.set(userId, { socket, session })
      socket.once('close', () => {
        if (this.active.get(userId)?.socket === socket) this.active.delete(userId)
      })
      admit()
      // Join the existing client group before retiring its old transport. Otherwise a
      // momentarily empty group would drop this player's lobby, queue and subscriptions.
      if (reconnect) previous.socket.close()
    })
    const settled = next.catch(() => {})
    this.transitions.set(userId, settled)
    try {
      await next
    } finally {
      if (this.transitions.get(userId) === settled) this.transitions.delete(userId)
    }
  }
}
