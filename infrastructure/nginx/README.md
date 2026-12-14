# Nginx (personal alternative to Caddy)

This is a drop-in alternative to `infrastructure/caddy/Caddyfile` for running
Namphar VC's reverse proxy as Nginx + certbot instead of Caddy, on a single
Linux machine you control (e.g. a home server reachable from the internet).
It is **not** part of the project's documented default deployment — see
`docs/architecture/deployment.md` for that. Routing matches the Caddyfile
exactly (`/api/*`, `/ws*`, `/livekit/*`, TLS 1.2/1.3 pinned).

## Prerequisites

- A domain name (a free dynamic-DNS hostname like DuckDNS/No-IP works fine)
  pointed at this machine's public IP.
- Ports 80 and 443 forwarded from your router to this machine.

## One-time setup

1. Replace `namphar-vc.example.com` in `infrastructure/nginx/nginx.conf` with
   your real domain (both `server_name` lines, and the two
   `ssl_certificate*` paths).
2. Run the bootstrap script with your domain and an email for Let's Encrypt
   renewal notices (add `staging` as a third argument to test against Let's
   Encrypt's staging endpoint first, which has a much higher rate limit but
   issues an untrusted cert):

   ```bash
   chmod +x infrastructure/nginx/init-letsencrypt.sh
   infrastructure/nginx/init-letsencrypt.sh your-domain.example.com you@example.com
   ```

3. Start everything else (explicitly omitting `caddy`, which this replaces):

   ```bash
   docker compose -f docker-compose.yml -f docker-compose.nginx.yml \
     up -d postgres redis api-server livekit coturn nginx certbot
   ```

Day-to-day, just reuse that same `up -d ...` command (or `down`) — the
`certbot` service renews the certificate automatically in the background, no
further action needed.

## Why not just `docker compose up -d`?

`docker-compose.nginx.yml` is deliberately **not** named
`docker-compose.override.yml`, so Docker Compose won't auto-merge it. Both
`caddy` (in `docker-compose.yml`) and `nginx` (here) bind host ports 80/443 —
starting both at once would fail. Always pass `-f` explicitly and list the
services you want, as above.
