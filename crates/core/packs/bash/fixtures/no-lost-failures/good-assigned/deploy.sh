#!/bin/bash
set -e

version() {
  [[ -f VERSION ]] || exit 1
  cat VERSION
}

deploy() {
  local version now=$(date +%s)
  version=$(version)
  scp app.tar "server:/srv/app-$version-$now"
}

deploy
