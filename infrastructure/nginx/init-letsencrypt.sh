#!/usr/bin/env bash
# One-time bootstrap for the personal Nginx + Let's Encrypt setup
# (docker-compose.nginx.yml). Not part of the project's documented default
# deployment - see infrastructure/nginx/README.md.
#
# nginx.conf references /etc/letsencrypt/live/$domain/{fullchain,privkey}.pem,
# but nginx refuses to start if those files don't exist yet, and certbot
# can't obtain a real certificate via the HTTP-01 webroot challenge until
# nginx is already serving that webroot on port 80. This script breaks that
# chicken-and-egg loop: it creates a throwaway self-signed cert so nginx can
# start, then replaces it with a real one from Let's Encrypt.
#
# Usage: infrastructure/nginx/init-letsencrypt.sh your-domain.example.com you@example.com
#   Add a third argument "staging" to hit Let's Encrypt's staging endpoint
#   first (much higher rate limit, untrusted cert) while testing.

set -euo pipefail

domain="${1:?Usage: $0 <domain> <email> [staging]}"
email="${2:?Usage: $0 <domain> <email> [staging]}"
staging_arg=""
if [[ "${3:-}" == "staging" ]]; then
  staging_arg="--staging"
fi

compose="docker compose -f docker-compose.yml -f docker-compose.nginx.yml"

echo "### Creating a dummy self-signed certificate for $domain ..."
$compose run --rm --entrypoint "\
  mkdir -p /etc/letsencrypt/live/$domain && \
  openssl req -x509 -nodes -newkey rsa:2048 -days 1 \
    -keyout '/etc/letsencrypt/live/$domain/privkey.pem' \
    -out '/etc/letsencrypt/live/$domain/fullchain.pem' \
    -subj '/CN=$domain'" certbot

echo "### Starting nginx with the dummy certificate ..."
$compose up -d --no-deps nginx

echo "### Deleting the dummy certificate ..."
$compose run --rm --entrypoint "rm -rf /etc/letsencrypt/live/$domain" certbot

echo "### Requesting a real certificate from Let's Encrypt ..."
$compose run --rm --entrypoint "\
  certbot certonly --webroot -w /var/www/certbot \
    -d $domain --email $email --agree-tos --no-eff-email $staging_arg" certbot

echo "### Reloading nginx with the real certificate ..."
$compose exec nginx nginx -s reload

echo "Done. $domain is now serving a real Let's Encrypt certificate."
