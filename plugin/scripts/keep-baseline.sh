#!/bin/sh
# Keeps Claude from accepting its own findings. The path of the edited file is on standard input.
if grep -Eq '"file_path" *: *"([^"]*/)?\.grasp/baseline\.lp"'; then
  echo "grasp: a human decides what goes in .grasp/baseline.lp. Fix the code instead, or ask the user." >&2
  exit 2
fi
