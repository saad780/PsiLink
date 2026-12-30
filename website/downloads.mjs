// An unrecognized platform should see the choices without starting an unrelated download.
export function preferredPlatform(userAgent = '') {
  if (/Android|Mobile|iPhone|iPad|iPod|CrOS|Windows Phone/i.test(userAgent)) return
  if (/Windows|Win32|Win64/i.test(userAgent)) return 'windows'
  if (/Linux/i.test(userAgent) && !/aarch64|arm(?:v|64)|i[3-6]86|riscv|ppc64/i.test(userAgent)) {
    return 'linux'
  }
}
