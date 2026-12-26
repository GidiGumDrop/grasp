#!/bin/bash
clean() {
  local dir=$1 extra=$2
  rm -rf "${dir:?}"/* ${extra:+"$extra"}
  rm -f $dir.log
}
clean "$HOME/My Files" ""
