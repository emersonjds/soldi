#!/usr/bin/env bash
# SOL-219: asserts the Caddy rules of a built soldi-web image (parity with crates/soldi-server/tests/web.rs).
# Usage: web/scripts/check-image.sh <image>
set -euo pipefail

image=${1:?usage: check-image.sh <image>}
name=soldi-check-$$
scripts=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
srv=$work/srv

cleanup() {
  docker rm -f "$name-web" "$name-api" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "check-image: FAIL $1" >&2
  exit 1
}
expect() {
  [[ "$2" == "$3" ]] || fail "$1: expected '$3', got '$2'"
}
# fetch <curl args...>: prints the status; the body and headers land in $work.
fetch() {
  curl -s --path-as-is -o "$work/body" -D "$work/headers" -w '%{http_code}' "$@"
}
header() {
  grep -i "^$1:" "$work/headers" | head -1 | cut -d' ' -f2- | tr -d '\r' || true
}
body_is() {
  cmp -s "$work/body" "$2" || fail "$1: body differs from ${2#"$srv"}"
}

stub=$(
  cat <<'JS'
require("node:http")
  .createServer((request, response) => {
    response.writeHead(200, {
      "content-type": "application/json",
      "content-security-policy": "default-src 'none'; frame-ancestors 'none'",
    });
    response.end(JSON.stringify({ method: request.method, url: request.url, headers: request.headers }));
  })
  .listen(9000);
JS
)

docker network create "$name" >/dev/null
docker run -d --name "$name-api" --network "$name" \
  node:24-alpine@sha256:da569d43a16b0fb87cfd57abdbf55e8bf7175a19683ebca4328bbddb68061a4c node -e "$stub" >/dev/null
docker run -d --name "$name-web" --network "$name" -p 127.0.0.1::8080 \
  -e SOLDI_API_UPSTREAM="http://$name-api:9000" "$image" >/dev/null
port=$(docker port "$name-web" 8080/tcp)
base=http://127.0.0.1:${port##*:}

for _ in $(seq 60); do
  [[ $(fetch "$base/api/ready" || true) == 200 ]] && break
  sleep 0.5
done
expect "ready" "$(fetch "$base/api/ready")" 200

docker cp -q "$name-web:/srv" "$srv"
policy=$(node "$scripts/csp-hashes.mjs" "$srv" | sed -E 's/^header \?Content-Security-Policy "(.*)"$/\1/')
[[ $policy == *"'sha256-"* ]] || fail "csp-hashes.mjs found no inline script in /srv"
# A page by folder and a file outside the export, which the real export lacks.
docker exec -u 0 "$name-web" sh -c 'mkdir /srv/check && echo folder > /srv/check/index.html && echo secret > /secret.txt'
echo folder >"$work/folder.html"

# Pages resolve like a static host.
for pair in /:index.html /index.html:index.html /mes:mes.html /mes/:mes.html "/mes?m=2026-11:mes.html" \
  /ajustes:ajustes.html /check:../folder.html; do
  uri=${pair%:*}
  expect "GET $uri" "$(fetch "$base$uri")" 200
  body_is "GET $uri" "$srv/${pair##*:}"
done
script=$(cd "$srv" && find _next/static -name '*.js' -print -quit)
expect "GET /$script" "$(fetch "$base/$script")" 200
body_is "GET /$script" "$srv/$script"
[[ $(header content-type) == *javascript* ]] || fail "GET /$script: content-type $(header content-type)"
expect "HEAD /mes" "$(fetch -I "$base/mes")" 200

# The page CSP is the hashed policy of the image's own export.
for uri in / /mes "/$script"; do
  fetch "$base$uri" >/dev/null
  expect "CSP $uri" "$(header content-security-policy)" "$policy"
done

# Client routes get index.html.
for uri in /lancar /para-onde-vai/2026-11 /mes/extra/deep; do
  expect "GET $uri" "$(fetch "$base$uri")" 200
  body_is "GET $uri" "$srv/index.html"
done

# A missing file with an extension gets 404.html with 404, still with the page headers.
expect "GET /_next/static/gone-123.js" "$(fetch "$base/_next/static/gone-123.js")" 404
body_is "GET /_next/static/gone-123.js" "$srv/404.html"
expect "CSP on 404" "$(header content-security-policy)" "$policy"
expect "nosniff on 404" "$(header x-content-type-options)" nosniff

# /api and every write reach the upstream, whose CSP wins.
for request in "GET /api" "GET /api/" "GET /api/x" "POST /anything" "POST /mes" "DELETE /"; do
  method=${request% *}
  uri=${request#* }
  expect "$request" "$(fetch -X "$method" "$base$uri")" 200
  grep -q "\"method\":\"$method\",\"url\":\"$uri\"" "$work/body" || fail "$request: did not reach the upstream"
  expect "CSP $request" "$(header content-security-policy)" "default-src 'none'; frame-ancestors 'none'"
done

# Files outside the export stay hidden.
for uri in /../secret.txt /%2e%2e/secret.txt /..%2fsecret.txt /check/../../secret.txt; do
  fetch "$base$uri" >/dev/null
  ! grep -q secret "$work/body" || fail "GET $uri: served a file outside /srv"
done

# www redirects to the bare domain keeping path and query; the bare domain is served as is.
expect "www" "$(fetch -H 'Host: www.getsoldi.app' "$base/mes?m=2026-11")" 308
expect "www location" "$(header location)" "https://getsoldi.app/mes?m=2026-11"
expect "bare" "$(fetch -H 'Host: getsoldi.app' "$base/mes")" 200
expect "bare location" "$(header location)" ""

# Default security headers.
fetch "$base/" >/dev/null
expect "nosniff" "$(header x-content-type-options)" nosniff
expect "referrer" "$(header referrer-policy)" strict-origin-when-cross-origin
expect "hsts" "$(header strict-transport-security)" "max-age=31536000; includeSubDomains"
expect "frame" "$(header x-frame-options)" DENY
expect "permissions" "$(header permissions-policy)" \
  "camera=(), microphone=(), geolocation=(), payment=(), usb=(), browsing-topics=()"

# gzip when asked.
fetch -H 'Accept-Encoding: gzip' "$base/" >/dev/null
expect "gzip" "$(header content-encoding)" gzip

# The proxy is transparent about the client (C7).
fetch -H 'Host: getsoldi.app' -H 'X-Forwarded-For: 1.2.3.4, 5.6.7.8' -H 'X-Forwarded-Proto: https' \
  "$base/api/echo" >/dev/null
for pair in '"host":"getsoldi.app"' '"x-forwarded-for":"1.2.3.4, 5.6.7.8"' '"x-forwarded-proto":"https"'; do
  grep -qF "$pair" "$work/body" || fail "C7: upstream did not get $pair: $(cat "$work/body")"
done

echo "check-image: all checks passed"
