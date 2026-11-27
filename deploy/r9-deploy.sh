#!/usr/bin/env bash
# Restricted deploy entrypoint for GitHub Actions.
# Installed as /usr/local/bin/r9-deploy and bound to one SSH key via
#   command="/usr/local/bin/r9-deploy",no-pty,no-port-forwarding,no-agent-forwarding,no-X11-forwarding ssh-ed25519 ...
# The client sends the git SHA as the command and a short-lived GHCR token on stdin.
set -euo pipefail
TAG="${SSH_ORIGINAL_COMMAND:-}"
[[ "$TAG" =~ ^[0-9a-f]{7,40}$ ]] || { echo "usage: ssh deploy@host <git-sha>  (token on stdin)" >&2; exit 2; }
IMAGE="ghcr.io/devskb666/r9-cloud-server:${TAG}"
DIR=/home/ubuntu/samplevault/owner-pilot
ENV_FILE="$DIR/pilot-runtime.env"
# Every long-running service, including the background workers that live in compose
# profiles (analysis/covers/waveforms). Leaving a worker out here means it never
# starts or keeps running an old image, and its queue never drains.
SERVICES=(api media import catalog-previews derive worker covers waveforms)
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
