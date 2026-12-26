#!/bin/bash
check_disk() { df -h; }
check_network() { ip link; }

for what in disk network; do
  "check_$what"
done
