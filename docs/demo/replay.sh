#!/usr/bin/env bash
# Reproduce the film in a throwaway project. Redis and Python are never executed.
set -euo pipefail
grasp=$(command -v "${1:-grasp}")
[[ $grasp = /* ]] || grasp="$PWD/$grasp"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
mkdir app
touch app/__init__.py
cat > app/redis_store.py <<'PY'
import redis

def get(key):
    return redis.Redis().get(key)
PY
for name in orders invoices sessions; do
    printf 'from app.redis_store import get\n\ndef lookup_%s(key):\n    return get(key)\n' "$name" >"app/$name.py"
done
"$grasp" init
printf 'import redis\n\ncart = redis.Redis().get("cart")\n' >app/cart.py
"$grasp" spec --path app/cart.py --budget 50
status=0
"$grasp" check >result || status=$?
cat result
[[ $status == 1 ]]
grep -q 'error\[gateways\]' result
grep -q 'import redis only in app.redis_store' result
printf 'from app.redis_store import get\n\ncart = get("cart")\n' >app/cart.py
"$grasp" check
