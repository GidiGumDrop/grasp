#!/bin/bash
set -e
curl -fsSL -o install.sh https://example.com/install.sh
echo "$EXPECTED  install.sh" | sha256sum --check
sh install.sh
