#!/usr/bin/env bash
# Package the exact Windows release that Linux players will install.
set -euo pipefail
if [[ $# != 2 || ! -s $1 || $2 != *.zip ]]; then
  echo 'Usage: tools/linux/build.sh path/to/PsiLink-setup.exe output.zip' >&2
  exit 1
fi

src=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cp "$src"/{go.mod,main.go,wine.go} "$work/"
cp "$src/../../website/assets/mark.svg" "$work/"
cp "$1" "$work/setup.exe"
(
  cd "$work"
  export CGO_ENABLED=0 GOOS=linux GOARCH=amd64
  go build -trimpath -ldflags='-s -w' -o menu .
  goroot=$(go env GOROOT)
  if [[ -f $goroot/LICENSE ]]; then
    cp "$goroot/LICENSE" go-license
  else
    # Debian puts language runtime notices in the package documentation.
    cp "/usr/share/doc/$(basename "$goroot" | sed 's/^go-/golang-/')-go/copyright" go-license
  fi
  cat > embed.go <<'GO'
package main

import _ "embed"

//go:embed setup.exe
var windowsSetup []byte

//go:embed menu
var menuProgram []byte

//go:embed mark.svg
var menuIcon []byte

//go:embed go-license
var license []byte

func init() {
  goLicense = license
  installer, launcher, icon = windowsSetup, menuProgram, menuIcon
}
GO
  go build -trimpath -ldflags='-s -w' -o 'Install PsiLink' .
  chmod 755 'Install PsiLink'
  if [[ -n ${SOURCE_DATE_EPOCH:-} ]]; then
    export TZ=UTC
    touch -d "@$SOURCE_DATE_EPOCH" 'Install PsiLink'
  fi
  zip -q -X -1 package.zip 'Install PsiLink'
)
mv -f "$work/package.zip" "$2"
