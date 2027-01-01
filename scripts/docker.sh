# Sourced on the host: `docker`, through `sudo -n` when this user may not use it directly. sudo drops the environment:
# the variables that the compose file reads are handed over by name.
if ! command docker info >/dev/null 2>&1 && command -v sudo >/dev/null 2>&1 && sudo -n docker info >/dev/null 2>&1; then
  docker() {
    local v pass=()
    for v in D256_CPUS D256_MEMORY D256_JOBS E2E_WORKERS D256_DOCKERFILE_SUM XWIN_ACCEPT_LICENSE COMPOSE_PROJECT_NAME; do
      [ -z "${!v+x}" ] || pass+=("$v=${!v}")
    done
    sudo -n env "${pass[@]}" docker "$@"
  }
fi
