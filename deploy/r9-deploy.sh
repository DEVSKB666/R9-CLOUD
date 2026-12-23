#!/usr/bin/env bash
# Restricted deploy entrypoint for GitHub Actions.
# Installed as /usr/local/bin/r9-deploy and bound to one SSH key via
#   command="/usr/local/bin/r9-deploy",no-pty,no-port-forwarding,no-agent-forwarding,no-X11-forwarding ssh-ed25519 ...
# The client sends the git SHA as the command and a short-lived GHCR token on stdin.
set -euo pipefail
CMD="${SSH_ORIGINAL_COMMAND:-}"
DIR=/home/ubuntu/samplevault/owner-pilot
ENV_FILE="$DIR/pilot-runtime.env"
usage() { echo "usage: ssh deploy@host <git-sha> | admin <git-sha>  (token on stdin)" >&2; exit 2; }

# ---- Admin Web: "admin <sha>" deploys only the admin service (compose profile "admin"). ----
if [[ "$CMD" =~ ^admin\ ([0-9a-f]{7,40})$ ]]; then
  TAG="${BASH_REMATCH[1]}"
  IMAGE="ghcr.io/devskb666/r9-cloud-admin:${TAG}"
  [ -f "$DIR/admin.env" ] || { echo "Missing $DIR/admin.env (see deploy/admin.env.example)" >&2; exit 3; }
  read -r TOKEN
  echo "$TOKEN" | sudo docker login ghcr.io -u devskb666 --password-stdin >/dev/null
  sudo docker pull -q "$IMAGE"
  sudo docker logout ghcr.io >/dev/null
  sudo grep -q '^SAMPLEVAULT_ADMIN_IMAGE=' "$ENV_FILE" || echo "SAMPLEVAULT_ADMIN_IMAGE=" | sudo tee -a "$ENV_FILE" >/dev/null
  PREVIOUS=$(sudo grep '^SAMPLEVAULT_ADMIN_IMAGE=' "$ENV_FILE" | cut -d= -f2)
  set_admin() { sudo sed -i "s#^SAMPLEVAULT_ADMIN_IMAGE=.*#SAMPLEVAULT_ADMIN_IMAGE=$1#" "$ENV_FILE"; }
  up_admin() { (cd "$DIR/deploy" && sudo docker compose --env-file ../pilot-runtime.env -f owner-pilot.compose.yaml --profile admin up -d admin); }
  admin_healthy() {
    for _ in $(seq 1 24); do
      [ "$(sudo docker inspect -f '{{.State.Health.Status}}' samplevault-owner-admin-1 2>/dev/null)" = healthy ] \
        && curl -fsS -m 10 http://127.0.0.1:58799/api/health >/dev/null && return 0
      sleep 5
    done
    return 1
  }
  echo "Deploying $IMAGE (previous: ${PREVIOUS:-none})"
  set_admin "$IMAGE"
  up_admin
  if admin_healthy; then
    echo "DEPLOYED admin $TAG"
    sudo docker images ghcr.io/devskb666/r9-cloud-admin --format '{{.ID}}' | tail -n +4 | xargs -r sudo docker rmi >/dev/null 2>&1 || true
    exit 0
  fi
  if [ -n "$PREVIOUS" ]; then
    echo "Health check failed; rolling back admin to $PREVIOUS" >&2
    set_admin "$PREVIOUS"
    up_admin
    admin_healthy && echo "ROLLED BACK admin to $PREVIOUS" >&2
  else
    echo "Health check failed on the first admin deploy; stopping it" >&2
    (cd "$DIR/deploy" && sudo docker compose --env-file ../pilot-runtime.env -f owner-pilot.compose.yaml --profile admin stop admin)
  fi
  exit 1
fi

# ---- Server: "<sha>" deploys the API, media and workers. ----
TAG="$CMD"
[[ "$TAG" =~ ^[0-9a-f]{7,40}$ ]] || usage
IMAGE="ghcr.io/devskb666/r9-cloud-server:${TAG}"
# Every long-running service, including the background workers that live in compose
# profiles (analysis/covers/waveforms). Leaving a worker out here means it never
# starts or keeps running an old image, and its queue never drains.
SERVICES=(agent api media import catalog-previews derive worker covers waveforms)
PROFILES=(--profile analysis --profile covers --profile waveforms)

read -r TOKEN
echo "$TOKEN" | sudo docker login ghcr.io -u devskb666 --password-stdin >/dev/null
sudo docker pull -q "$IMAGE"
sudo docker logout ghcr.io >/dev/null

PREVIOUS=$(sudo grep '^SAMPLEVAULT_OWNER_IMAGE=' "$ENV_FILE" | cut -d= -f2)
set_image() { sudo sed -i "s#^SAMPLEVAULT_OWNER_IMAGE=.*#SAMPLEVAULT_OWNER_IMAGE=$1#" "$ENV_FILE"; }
up() {
  # The Cloudflare tunnel is part of this compose project (service "tunnel") and is
  # left running across app deploys so public traffic never drops.
  (cd "$DIR/deploy" && sudo docker compose --env-file ../pilot-runtime.env -f owner-pilot.compose.yaml "${PROFILES[@]}" up -d "${SERVICES[@]}")
}
healthy() {
  for _ in $(seq 1 36); do
    states=$(sudo docker inspect -f '{{.State.Health.Status}}' samplevault-owner-api-1 samplevault-owner-media-1 2>/dev/null | sort -u)
    # Check the published loopback ports. Cloudflare answers requests from the
    # origin's own IP with 403, so the public check runs from the CI runner.
    if [ "$states" = "healthy" ] && curl -fsS -m 10 http://127.0.0.1:58797/health >/dev/null \
       && curl -fsS -m 10 http://127.0.0.1:58798/health >/dev/null; then
      return 0
    fi
    sleep 5
  done
  return 1
}

echo "Deploying $IMAGE (previous: $PREVIOUS)"
set_image "$IMAGE"
up
if healthy; then
  echo "DEPLOYED $TAG"
  # Keep the three most recent R9 images for rollback.
  sudo docker images ghcr.io/devskb666/r9-cloud-server --format '{{.ID}}' | tail -n +4 | xargs -r sudo docker rmi >/dev/null 2>&1 || true
  exit 0
fi
echo "Health check failed; rolling back to $PREVIOUS" >&2
set_image "$PREVIOUS"
up
healthy && echo "ROLLED BACK to $PREVIOUS" >&2
exit 1
