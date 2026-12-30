#!/bin/sh
# 列出编进安装包的开源库和许可证全文，写进应用的资源。升级依赖后重新运行。
set -e
cd "$(dirname "$0")"
{
  # 安卓这边的库都是 Apache License 2.0，全文在下面 gvisor.dev/gvisor 那一段里
  printf 'AndroidX、Kotlin\n\nApache License 2.0: https://www.apache.org/licenses/LICENSE-2.0\n'
  printf '\n----------------------------------------\n\n'
  GOOS=android GOARCH=arm64 CGO_ENABLED=1 go list -tags="$(cat tags)" -deps \
    -f '{{with .Module}}{{if not .Main}}{{.Path}} {{.Version}} {{.Dir}}{{end}}{{end}}' . | sort -u |
    while read -r path version dir; do
      [ -n "$path" ] || continue
      printf '%s %s\n\n' "$path" "$version"
      cat "$dir"/LICENSE*
      printf '\n----------------------------------------\n\n'
    done
  printf 'Go\n\n'
  cat "$(go env GOROOT)/LICENSE"
} > ../src/main/res/raw/licenses.txt
