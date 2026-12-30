import assert from 'node:assert/strict'
import { access, readFile } from 'node:fs/promises'
import test from 'node:test'
import { changelogPage, creditsPage, homePage } from './pages.mjs'

const latest = {
  version: '1.2.3',
  date: '2026-01-01T00:00:00Z',
  commit: '123abcd',
  page: 'https://example.org/releases/1.2.3',
  installer: { size: 17 * 1024 * 1024, url: 'https://example.org/setup.exe' },
  notes: 'Controls\n- A < B & C\n- Another change',
}

test('the homepage links to the current download and shows its release details', () => {
  const html = homePage([latest, { ...latest, version: '1.2.2' }], 'Windows NT 10.0')
  assert.match(html, /href="\/download\/windows"/)
  assert.match(html, /href="\/changelog"[^>]*>v1\.2\.3</)
  assert.match(html, /17 MB/)
  assert.match(html, /\/tools\/linux\/README\.md">Linux setup<\/a>/)
  assert.doesNotMatch(html, /1\.2\.2/)
})

test('the homepage selects and prioritizes the same random map on first paint', t => {
  const maps = ['ashworld', 'jungle', 'ice', 'space']
  let index = 0
  t.mock.method(Math, 'random', () => (index + 0.5) / maps.length)
  for (; index < maps.length; index++) {
    const html = homePage([latest])
    const choices = [...html.matchAll(/name="landscape"[^>]*value="(\w+)"[^>]*>/g)]
    assert.deepEqual(choices.map(m => m[1]), maps)
    assert.deepEqual(choices.filter(m => m[0].includes(' checked')).map(m => m[1]), [maps[index]])
    const priority = [...html.matchAll(/src="\/assets\/(\w+)\.webp"[^>]*fetchpriority="high"/g)]
    assert.deepEqual(priority.map(m => m[1]), [maps[index]])
    assert.match(html, /<script defer src="\/assets\/landscapes\.js"/)
  }
  assert.doesNotMatch(changelogPage([latest]), /<script/)
  assert.doesNotMatch(creditsPage(), /<script/)
})

test('a missing release feed keeps setup instructions and alternative sources available', () => {
  const html = homePage([])
  assert.doesNotMatch(html, /href="\/download\/windows"/)
  assert.match(html, /\/releases"/)
  assert.match(html, /id="play"/)
  assert.match(changelogPage([]), /No release information/)
  assert.match(creditsPage(), /package list is unavailable/)
})

test('the changelog marks one latest build and renders release notes as text', () => {
  const html = changelogPage([latest, { ...latest, version: '1.2.2', notes: '' }])
  assert.equal(html.match(/>Latest</g)?.length, 1)
  assert.ok(html.includes(`href="${latest.installer.url}"`))
  assert.match(html, /<li>A &lt; B &amp; C<\/li><li>Another change<\/li>/)
})

test('credits keep both package lists and their license information', () => {
  const html = creditsPage({
    ...latest,
    rust: [{ name: 'crate', version: '1', license: 'MIT' }],
    npm: [{ name: '<package>', version: '2', license: 'BSD-2-Clause' }],
  })
  assert.match(html, /<td>crate<\/td><td>1<\/td><td>MIT<\/td>/)
  assert.match(html, /<td>&lt;package&gt;<\/td><td>2<\/td><td>BSD-2-Clause<\/td>/)
})

test('every local asset is in the deployment directory', async () => {
  const css = await readFile(new URL('assets/site.css', import.meta.url), 'utf8')
  const pages = [homePage([latest]), changelogPage([latest]), creditsPage(), css].join('\n')
  const paths = new Set([...pages.matchAll(/\/assets\/[a-z0-9-]+\.[a-z0-9]+/g)].map(m => m[0]))
  for (const race of ['terran', 'zerg', 'protoss']) {
    assert.ok(paths.has(`/assets/hud-${race}.webp`))
  }
  for (const path of paths) await access(new URL('.' + path, import.meta.url))
})

const linux = { size: 21 * 1024 * 1024, url: 'https://example.org/linux.zip' }
const builds = [{ ...latest, linux }]

test('desktop visitors see their installer first and can always choose the other one', () => {
  for (const [ua, platform, size] of [
    ['Mozilla/5.0 (X11; Linux x86_64)', 'linux', 21],
    ['Mozilla/5.0 (Windows NT 10.0; Win64; x64)', 'windows', 17],
  ]) {
    const html = homePage(builds, ua)
    assert.ok(html.includes(`class="download" href="/download/${platform}"`))
    assert.ok(html.includes(`${size} MB`))
    assert.equal(html.match(/class="download"/g)?.length, 1)
    assert.match(html, /href="\/download\/windows">Windows \(.exe\)/)
    assert.match(html, /href="\/download\/linux">Linux \(.zip\)/)
  }
  assert.ok(changelogPage(builds).includes(`href="${linux.url}"`))
  assert.doesNotMatch(homePage([latest, ...builds], 'Linux'), /href="\/download\/linux"/)
})

test('phones, Macs and unknown devices see the two explicit choices', () => {
  for (const ua of ['Linux; Android 14', 'Macintosh', 'iPhone', 'Linux aarch64', '']) {
    const html = homePage(builds, ua)
    assert.match(html, /class="download" href="\/download\/windows"/)
    assert.match(html, /class="download" href="\/download\/linux"/)
    assert.match(html, /id="downloads"/)
  }
})
