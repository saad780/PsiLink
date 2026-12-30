import assert from 'node:assert/strict'
import test from 'node:test'
import { builds } from './builds.mjs'

test('only the Linux ZIP from the same version and commit is offered', async t => {
  const preview = process.env.UNSPIRE_PREVIEW_BUILDS
  delete process.env.UNSPIRE_PREVIEW_BUILDS
  t.after(() => {
    if (preview !== undefined) process.env.UNSPIRE_PREVIEW_BUILDS = preview
  })
  const release = (commit, date, brand = 'PsiLink') => ({
    tag_name: `${brand.toLowerCase()}-1.2.3-${commit}`,
    published_at: date,
    assets: [
      { name: 'unrelated.exe', browser_download_url: 'https://example.org/unrelated.exe' },
      {
        name: `${brand}-setup-1.2.3-${commit}.exe`,
        browser_download_url: 'https://example.org/setup.exe',
      },
      {
        name: `${brand}-Linux-1.2.3-123abcd.zip`,
        browser_download_url: 'https://example.org/linux.zip',
        size: 123,
      },
    ],
  })
  t.mock.method(globalThis, 'fetch', async () =>
    Response.json([release('123abcd', '2026-01-01', 'Unspire'), release('567abcd', '2026-01-02')]),
  )
  const [latest, older] = await builds()
  assert.equal(latest.installer.name, 'PsiLink-setup-1.2.3-567abcd.exe')
  assert.equal(older.installer.name, 'Unspire-setup-1.2.3-123abcd.exe')
  assert.equal(latest.linux, undefined)
  assert.equal(latest.installer.url, 'https://example.org/setup.exe')
  assert.deepEqual(older.linux, { url: 'https://example.org/linux.zip', size: 123 })
})
