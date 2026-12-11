#!/bin/bash
# Runs the engine with its stderr held back until after it exits, the order a busy machine can read them in.
exec 2> >(sleep 0.5; cat >&2)
exec "$SLOW_STDERR_ENGINE" "$@"
