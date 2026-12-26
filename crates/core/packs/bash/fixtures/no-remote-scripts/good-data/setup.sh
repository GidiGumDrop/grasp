#!/bin/bash
curl -fsSL https://example.com/versions.json | jq -r .latest
