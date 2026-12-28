import { timingSafeEqual } from 'node:crypto'
import { mkdirSync } from 'node:fs'
import { isIPv6 } from 'node:net'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'

const MAX_BYTES = 32 * 1024
const PAGE_SIZE = 25
const VERSION = /^\d{1,6}\.\d{1,6}\.\d{1,6}$/
// Keep the standalone site in sync with the display name rules in common/constants.ts.
const PLAYER = /^(?!\.{1,2}$)[A-Za-z0-9`~!$^&*()[\]\-_+=.{}]{1,16}$/

// Also scrub ordinary IP literals pasted into a message, before it reaches disk.
function redactAddresses(text) {
  return text
    .replace(/[a-f\d:]+/gi, value => (isIPv6(value) ? '[address removed]' : value))
    .replace(/(?:\d{1,3}\.){3}\d{1,3}/g, '[address removed]')
}

export function openFeedback(directory, key) {
  const expected = key && /^[a-f0-9]{64}$/.test(key) ? Buffer.from(key) : undefined
  mkdirSync(directory, { recursive: true })
  const db = new DatabaseSync(path.join(directory, 'feedback.sqlite'))
  db.exec(`
    PRAGMA busy_timeout = 5000;
    PRAGMA journal_mode = WAL;
    BEGIN IMMEDIATE;
    CREATE TABLE IF NOT EXISTS feedback (
      id INTEGER PRIMARY KEY,
      created TEXT NOT NULL,
      version TEXT NOT NULL,
      player TEXT,
      message TEXT NOT NULL
    );
  `)
  // Existing messages predate attribution. Preserve them without guessing who wrote them.
  if (!db.prepare("SELECT 1 FROM pragma_table_info('feedback') WHERE name = 'player'").get()) {
    db.exec('ALTER TABLE feedback ADD COLUMN player TEXT')
  }
  db.exec('COMMIT')
  const insert = db.prepare(
    'INSERT INTO feedback (created, version, player, message) VALUES (?, ?, ?, ?)',
  )
  const versions = db.prepare('SELECT version FROM feedback GROUP BY version ORDER BY max(id) DESC')
  const filter = `WHERE (? = '' OR version = ?) AND
    (instr(lower(message), lower(?)) > 0 OR instr(lower(player), lower(?)) > 0)`
  const count = db.prepare(`SELECT count(*) AS total FROM feedback ${filter}`)
  const page = db.prepare(`SELECT * FROM feedback ${filter} ORDER BY id DESC LIMIT ? OFFSET ?`)

  // The game gateway limits each client. Cap aggregate writes here as well.
  let minute = 0
  let attempts = 0
  return {
    close: () => db.close(),
    async submit(req) {
      const supplied = Buffer.from(req.headers['x-unspire-feedback-key'] ?? '')
      if (
        !expected ||
        supplied.length !== expected.length ||
        !timingSafeEqual(expected, supplied)
      ) {
        return 403
      }
      const player = req.headers['x-unspire-player']
      if (typeof player !== 'string' || !PLAYER.test(player)) return 403
      const now = Math.floor(Date.now() / 60000)
      if (now !== minute) {
        attempts = 0
        minute = now
      }
      if (attempts >= 120) return 429
      attempts++
      if (req.headers['content-type']?.split(';')[0].trim() !== 'application/json') return 415
      if (Number(req.headers['content-length']) > MAX_BYTES) return 413
      const chunks = []
      let size = 0
      for await (const chunk of req) {
        size += chunk.length
        if (size > MAX_BYTES) return 413
        chunks.push(chunk)
      }
      let data
      try {
        data = JSON.parse(Buffer.concat(chunks).toString('utf8'))
      } catch {
        return 400
      }
      if (
        typeof data?.message !== 'string' ||
        !data.message.trim() ||
        data.message.includes('\0') ||
        data.message.length > 4800 ||
        typeof data.appVersion !== 'string' ||
        !VERSION.test(data.appVersion) ||
        Object.keys(data).length !== 2
      ) {
        return 400
      }
      insert.run(
        new Date().toISOString(),
        data.appVersion,
        redactAddresses(player),
        redactAddresses(data.message.trim()),
      )
      return 204
    },
    list(params) {
      const query = (params.get('q') ?? '').trim().slice(0, 160)
      const version = VERSION.test(params.get('version')) ? params.get('version') : ''
      const filters = [version, version, query, query]
      const { total } = count.get(...filters)
      const pages = Math.max(1, Math.ceil(total / PAGE_SIZE))
      const current = Math.min(pages, Math.max(1, parseInt(params.get('page'), 10) || 1))
      return {
        query,
        version,
        current,
        pages,
        total,
        versions: versions.all().map(row => row.version),
        messages: page.all(...filters, PAGE_SIZE, (current - 1) * PAGE_SIZE),
      }
    },
  }
}
