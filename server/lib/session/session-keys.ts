import { SbUserId } from '../../../common/users/sb-user-id'

export function sessionKey(userId: SbUserId, sessionId: string) {
  return `sessions:${userId}:${sessionId}`
}

/**
 * Key for the set of session IDs belonging to a user, used to look up their sessions without
 * scanning the whole keyspace. Its TTL is refreshed alongside any member session's activity, so
 * it always outlives its live members; sessionIds whose underlying keys have since expired may
 * linger in the set, so consumers must tolerate deleting keys that no longer exist.
 */
export function userSessionsKey(userId: SbUserId) {
  return `user-sessions:${userId}`
}
