# syntax=docker/dockerfile:1
# D64: soldi-web as its own service. Caddy serves the export and proxies /api to SOLDI_API_UPSTREAM (no default).
# No BuildKit cache mounts: Railway's builder rejects cache ids without its service prefix.

FROM node:24-trixie-slim@sha256:a6155384446670e9719bdc4fd0ebe4d4b29fb32a8d6aa523da3547a6cfbcf22c AS web
WORKDIR /web
RUN corepack enable
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY . ./
# Railway passes service variables as build args; the static export inlines it.
ARG NEXT_PUBLIC_SENTRY_DSN
ENV NEXT_PUBLIC_SENTRY_DSN=$NEXT_PUBLIC_SENTRY_DSN
RUN pnpm build && node scripts/csp-hashes.mjs out > csp.caddy

FROM caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0
COPY --from=web /web/out /srv
COPY --from=web /web/csp.caddy /etc/caddy/csp.caddy
COPY Caddyfile /etc/caddy/Caddyfile
ENV PORT=8080 XDG_DATA_HOME=/tmp/caddy XDG_CONFIG_HOME=/tmp/caddy
USER nobody
EXPOSE 8080
