#!/bin/bash
# =============================================================================
# beerstat_api — deploy the Docker image on gunlinux.ru.
#
# Runs ON the server, invoked by .github/workflows/deploy.yaml over SSH with
# DEPLOY_TAG=<commit short SHA> exported. The image is built and pushed in CI
# (public repo gunlinuxloki/beerstat_api — no registry login needed here).
# =============================================================================
set -euo pipefail

REPO_DIR="/home/loki/projects/bot/beerstat_api"
BRANCH="main"
IMAGE="gunlinuxloki/beerstat_api"
UNIT="bs.gunlinux.ru"

cd "$REPO_DIR" || exit 1

TAG="${DEPLOY_TAG:?DEPLOY_TAG is required (commit short SHA)}"

git remote set-url origin git@github.com:gunlinux/beerstat_api.git
git fetch --all
git reset --hard "origin/$BRANCH"

if [ ! -f deploy/bs.gunlinux.ru.service ]; then
    echo "ERROR: origin/$BRANCH lacks deploy/bs.gunlinux.ru.service — refusing to deploy." >&2
    exit 1
fi

if [ ! -f .env ]; then
    echo "ERROR: $REPO_DIR/.env is missing (SENTRY_DSN) — refusing to deploy." >&2
    exit 1
fi

SNIPPET_SRC="deploy/nginx/bs.gunlinux.ru-static.conf"
SNIPPET_DST="/etc/nginx/snippets/bs.gunlinux.ru-static.conf"
SITE="/etc/nginx/sites-available/bs.gunlinux.ru"
sudo mkdir -p /etc/nginx/snippets
sudo install -m 644 "$SNIPPET_SRC" "$SNIPPET_DST"
if [ ! -f "$SITE" ]; then
    echo "ERROR: $SITE is missing — cannot configure nginx static serving." >&2
    exit 1
fi
if ! grep -qF "$SNIPPET_DST" "$SITE"; then
    BACKUP="$(mktemp)"
    sudo cp "$SITE" "$BACKUP"
    sudo sed -i "/^[[:space:]]*listen[[:space:]]*443.*;/a\\    include $SNIPPET_DST;" "$SITE"
    if ! grep -qF "$SNIPPET_DST" "$SITE" || ! sudo nginx -t; then
        sudo cp "$BACKUP" "$SITE"
        rm -f "$BACKUP"
        echo "ERROR: failed to enable $SNIPPET_DST in $SITE — restored previous config." >&2
        exit 1
    fi
    rm -f "$BACKUP"
fi
sudo nginx -t
sudo systemctl reload nginx

docker pull "$IMAGE:$TAG" >/dev/null

sed -e "s|@IMAGE_TAG@|$TAG|g" deploy/bs.gunlinux.ru.service \
    | sudo tee "/etc/systemd/system/$UNIT.service" >/dev/null
sudo systemctl daemon-reload
sudo systemctl enable "$UNIT.service" >/dev/null

CURRENT="$(docker inspect --format '{{.Config.Image}}' beerstat_api 2>/dev/null || true)"
if [ "$CURRENT" != "$IMAGE:$TAG" ]; then
    sudo systemctl restart "$UNIT.service"
else
    sudo systemctl start "$UNIT.service"
fi

sleep 3
if ! docker ps --format '{{.Names}}' | grep -qx beerstat_api; then
    echo "WARNING: container beerstat_api is not running — check: journalctl -u $UNIT" >&2
    sudo journalctl -u "$UNIT.service" -n 20 --no-pager >&2 || true
    exit 1
fi

echo "Deployment completed: $IMAGE:$TAG"
