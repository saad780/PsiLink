import assert from 'node:assert/strict'
import { randomBytes } from 'node:crypto'
import { mkdtempSync, rmSync } from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { Readable } from 'node:stream'
import test from 'node:test'
import { openFeedback } from './feedback.mjs'
import { feedbackPage, homePage } from './pages.mjs'

const key = randomBytes(32).toString('hex')
const note = { message: '  More workers  ', appVersion: '12.10.4' }

function request(body, credential = key, type = 'application/json') {
  const req = Readable.from([Buffer.from(typeof body === 'string' ? body : JSON.stringify(body))])
  req.headers = {
    'content-type': type,
    'x-unspire-feedback-key': credential,
    'x-unspire-player': 'Pilot',
  }
  return req
}

function setup(t, secret = key) {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'feedback-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return openFeedback(dir, secret)
}

test('submissions require the server credential and fail closed if unconfigured', async t => {
  const disabled = setup(t, '')
  assert.equal(await disabled.submit(request(note)), 403)
  disabled.close()
  const store = setup(t)
  for (const bad of [null, '', 'guest', 'f'.repeat(64)]) {
    assert.equal(await store.submit(request(note, bad)), 403)
  }
  assert.equal(store.list(new URLSearchParams()).total, 0)
  assert.doesNotMatch(homePage([]), /href="\/feedback/)
  store.close()
})

test('requires a valid session name and rejects any author in the JSON body', async t => {
  const store = setup(t)
  for (const player of [undefined, '', 'x'.repeat(17), 'Alice, Bob', '<b>Echo</b>', 'a\nb']) {
    const req = request(note)
    req.headers['x-unspire-player'] = player
    assert.equal(await store.submit(req), 403)
  }
  assert.equal(await store.submit(request({ ...note, player: 'Impostor' })), 400)
  const trusted = request(note)
  trusted.headers['x-unspire-player'] = '[A&B]Pilot'
  assert.equal(await store.submit(trusted), 204)
  const result = store.list(new URLSearchParams('q=piLOT'))
  assert.equal(result.total, 1)
  assert.equal(result.messages[0].player, '[A&B]Pilot')
  assert.match(feedbackPage(result), /<strong>\[A&amp;B\]Pilot<\/strong>/)
  assert.equal(store.list(new URLSearchParams('q=pilot&version=1.0.0')).total, 0)
  const address = request(note)
  address.headers['x-unspire-player'] = '192.0.2.10'
  assert.equal(await store.submit(address), 204)
  assert.equal(store.list(new URLSearchParams()).messages[0].player, '[address removed]')
  store.close()
})

test('upgrades the original database without attributing historical messages', async t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'feedback-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const db = new DatabaseSync(path.join(dir, 'feedback.sqlite'))
  db.exec(`CREATE TABLE feedback (id INTEGER PRIMARY KEY, created TEXT NOT NULL,
    version TEXT NOT NULL, message TEXT NOT NULL);
    INSERT INTO feedback VALUES (1, '2026-12-01T12:34:00Z', '12.10.3', 'Earlier text');`)
  db.close()
  const store = openFeedback(dir, key)
  assert.equal(await store.submit(request(note)), 204)
  store.close()
  const reopened = openFeedback(dir, key)
  const result = reopened.list(new URLSearchParams())
  assert.deepEqual(
    result.messages.map(row => row.player),
    ['Pilot', null],
  )
  assert.match(feedbackPage(result), /Name unavailable/)
  assert.equal(reopened.list(new URLSearchParams('q=earlier')).total, 1)
  reopened.close()
})

test('accepts only bounded messages and a release version', async t => {
  const store = setup(t)
  for (const bad of [
    'malformed',
    null,
    {},
    { ...note, user: 123 },
    { ...note, message: ' \n ' },
    { ...note, message: 'a'.repeat(4801) },
    { ...note, message: 'a\0b' },
    { ...note, appVersion: '12.0.0.1' },
  ]) {
    assert.equal(await store.submit(request(bad)), 400)
  }
  assert.equal(await store.submit(request(note, key, 'text/plain')), 415)
  assert.equal(await store.submit(request('a'.repeat(32769))), 413)
  assert.equal(store.list(new URLSearchParams()).total, 0)
  store.close()
})

test('saved messages survive reopen, redact pasted IPs and render as text', async t => {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'feedback-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const store = openFeedback(dir, key)
  const message = '  <script> 🎮 192.0.2.10:1234 [2001:db8::10] 12:45  '
  assert.equal(await store.submit(request({ ...note, message })), 204)
  store.close()
  const reopened = openFeedback(dir)
  const result = reopened.list(new URLSearchParams())
  assert.equal(
    result.messages[0].message,
    '<script> 🎮 [address removed]:1234 [[address removed]] 12:45',
  )
  assert.deepEqual(Object.keys(result.messages[0]).sort(), [
    'created',
    'id',
    'message',
    'player',
    'version',
  ])
  const html = feedbackPage(result)
  assert.match(html, /&lt;script&gt;/)
  assert.doesNotMatch(html, /<script>|192\.0\.2|2001:db8/)
  reopened.close()
})

test('filters, searches, paginates and shows the newest first', async t => {
  const store = setup(t)
  for (let i = 0; i < 26; i++) assert.equal(await store.submit(request(note)), 204)
  assert.equal(
    await store.submit(request({ ...note, message: 'Clock', appVersion: '12.10.5' })),
    204,
  )
  const list = query => store.list(new URLSearchParams(query))
  assert.equal(list('').messages[0].message, 'Clock')
  assert.equal(list('').messages.length, 25)
  assert.equal(list('page=2').messages.length, 2)
  assert.equal(list('q=WORKers&version=12.10.4').total, 26)
  assert.equal(list('q=workers&version=12.10.5').total, 0)
  assert.doesNotMatch(feedbackPage(list('q="><script>')), /<script>/)
  store.close()
})
