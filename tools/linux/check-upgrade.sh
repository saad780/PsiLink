#!/usr/bin/env bash
# Exercise the restart path used by released updaters in an isolated Wine profile.
set -euo pipefail
if [[ $# != 1 || ! -s "$1" ]]; then
  echo 'Usage: xvfb-run -a tools/linux/check-upgrade.sh path/to/PsiLink-setup.exe' >&2
  exit 1
fi
work=$(mktemp -d)
export WINEPREFIX="$work/Upgrade test" WINEDLLOVERRIDES='mscoree,mshtml=' WINEDEBUG=-all
trap 'wineserver -k || true; rm -rf -- "$work"' EXIT
curl -fsSL --retry 3 --proto '=https' -o "$work/previous.exe" \
  'https://github.com/saad780/PsiLink/releases/download/unspire-12.10.7-fa21fa6/Unspire-setup-12.10.7-fa21fa6.exe'
echo "e4db3b79331d037c0a124fd099133f57c3dfcfbfd81764826de440fd3669f526  $work/previous.exe" | sha256sum --check
wine cmd.exe /c ver
wineserver -w
wine "$work/previous.exe" /S
user="$WINEPREFIX/drive_c/users/$USER/AppData"
dir="$user/Local/Programs/Unspire"
test -s "$dir/Unspire.exe"
mkdir -p "$user/Roaming/Unspire-Local"
servers="$user/Roaming/Unspire-Local/servers.json"
echo '["192.0.2.5"]' >"$servers"
for pass in upgrade repeat; do
  echo "Checking $pass"
  wine "$1" --updated /S
  test -s "$dir/PsiLink.exe"
  cmp "$dir/PsiLink.exe" "$dir/Unspire.exe"
  grep -Fxq '["192.0.2.5"]' "$servers"
  for scheme in psilink unspire rallyroom; do
    wine reg query "HKCU\Software\Classes\\$scheme\shell\open\command" /ve | grep -Fi 'PsiLink.exe'
  done
done
