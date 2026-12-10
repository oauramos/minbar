#!/bin/sh
# The hook path MinBar 0.2 wrote into ~/.claude/settings.json. Kept so those
# hooks keep working after an upgrade, until `minbar hooks install` (or
# `minbar setup`) replaces them with libexec's clawd-hook.
exec "$(dirname "$0")/../../../../libexec/minbar/clawd-hook" "$@"
