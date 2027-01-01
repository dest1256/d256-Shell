# Sourced at the top of a script that belongs in the dev container: started on the host, it runs itself there (dev.sh).
[ -f /.dockerenv ] || exec bash scripts/dev.sh bash "scripts/$(basename "$0")" "$@"
