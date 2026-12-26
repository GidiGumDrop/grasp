#!/bin/bash
clean() {
  local dir=$1
  sudo rm -rf $dir/cache
}
clean "$HOME/My Files"
