#!/bin/bash
set -e

version() {
  if [[ ! -f VERSION ]]; then
    echo "no VERSION here" >&2
    exit 1
  fi
  cat VERSION
}

deploy() {
  local version=$(version)
  scp app.tar "server:/srv/app-$version"
}

deploy
