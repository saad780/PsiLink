import { expect, test, vi } from 'vitest'
import { privateGameRoute, resolveServerOrigin, serverAddress, serverOrigin } from './rally-server'

test('only direct server addresses can become account origins', () => {
  expect(serverOrigin(' 192.0.2.1:443 ')).toBe('https://192.0.2.1')
  expect(serverOrigin('192.0.2.1:8433')).toBe('https://192.0.2.1:8433')
  for (const bad of [
    'server.example.com',
    'https://192.0.2.1',
    '192.0.2.1@host',
    '192.0.2.1/path',
    '001.2.3.4',
    '1.2.3.4:0',
    '1.2.3.4:65536',
    '1.2.3.256',
    '',
  ]) {
    expect(serverOrigin(bad)).toBeUndefined()
  }
})

test('the picker accepts normalized hostnames and preserves direct addresses', async () => {
  expect(serverAddress('  My-Server.Example.com  ')).toBe('my-server.example.com')
  expect(serverAddress('192.0.2.1:443')).toBe('192.0.2.1')
  expect(serverAddress('192.0.2.1:15443')).toBe('192.0.2.1:15443')
  const request = vi.fn()
  for (const input of [
    'localhost',
    'https://example.com',
    'host.example.com:15443',
    'a..com',
    '-a.com',
    'a-.com',
    'a.com.',
    'name@example.com',
    'a.com/path',
    'a.com?port=443',
    'a.com#fragment',
    'a.com" autofocus="',
    '127.1',
    '127.0.0.256',
    '127.0.0.0x10',
    'a'.repeat(64) + '.com',
    'test.'.repeat(51) + 'com',
  ]) {
    expect(serverAddress(input)).toBeUndefined()
    expect(await resolveServerOrigin(input, request)).toBeUndefined()
  }
  expect(await resolveServerOrigin('192.168.1.5:15443', request)).toBe('https://192.168.1.5:15443')
  expect(request).not.toHaveBeenCalled()
})

test('a name resolves to the same origin and private game route as entering the IP and port', async () => {
  const request = vi.fn(async () => new Response('192.0.2.1:15443\r\n'))
  const origin = await resolveServerOrigin('Server.Example.com', request)
  expect(request).toHaveBeenCalledWith('https://server.example.com/.well-known/psilink', {
    credentials: 'omit',
    redirect: 'error',
    cache: 'no-store',
    signal: expect.any(AbortSignal),
  })
  expect(origin).toBe(serverOrigin('192.0.2.1:15443'))
  expect(privateGameRoute(origin, 'MAP 192.0.2.1:15443 192.168.1.5:15443')).toBe('192.168.1.5')
})

test('lookup accepts one bounded endpoint and rejects errors, URLs, names and local destinations', async () => {
  const resolve = (reply: Response) => resolveServerOrigin('server.example.com', async () => reply)
  expect(await resolve(new Response('192.0.2.1'))).toBe('https://192.0.2.1')
  expect(await resolve(new Response('192.0.2.1', { status: 404 }))).toBeUndefined()
  expect(await resolve(new Response(null, { status: 204 }))).toBeUndefined()
  for (const body of [
    'https://192.0.2.1',
    'server.example.com',
    '192.0.2.1:65536',
    '192.0.2.1\n192.0.2.2',
    '192.0.2.1' + ' '.repeat(64),
    '0.0.0.0',
    '127.0.0.1:8443',
    '10.1.2.3',
    '100.64.0.1',
    '169.254.169.254',
    '172.31.0.1',
    '192.168.0.1',
    '255.255.255.255',
  ]) {
    expect(await resolve(new Response(body))).toBeUndefined()
  }
})

test('only an exact launcher mapping to the same port on the LAN reaches the game', () => {
  const origin = 'https://192.0.2.1:5555'
  const rule = 'MAP 192.0.2.1:5555 192.168.1.5:5555'
  expect(privateGameRoute(origin, rule)).toBe('192.168.1.5')
  expect(privateGameRoute(origin, 'EXCLUDE localhost, ' + rule)).toBe('192.168.1.5')
  for (const other of ['*', '192.0.2.2:5555', '192.0.2.1:443', '192.0.2.1']) {
    expect(privateGameRoute(origin, rule.replace('192.0.2.1:5555', other))).toBeUndefined()
  }
  for (const dest of ['localhost:5555', '10.1.1.1:443', '192.0.2.2:5555', '169.254.1.1:5555']) {
    expect(privateGameRoute(origin, rule.replace('192.168.1.5:5555', dest))).toBeUndefined()
  }
})
