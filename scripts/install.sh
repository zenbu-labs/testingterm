#!/bin/sh
set -eu

VERSION="__VERSION__"
CHANNEL="__CHANNEL__"
NODE="__NODE__"
BASE="${TESTINGTERM_RELEASES:-__BASE__}"
TARGETS="__TARGETS__"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) TARGET=darwin-arm64 ;;
  Darwin-x86_64)
    if [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" = 1 ]; then TARGET=darwin-arm64; else TARGET=darwin-x64; fi
    ;;
  Linux-x86_64 | Linux-amd64) TARGET=linux-x64 ;;
  Linux-aarch64 | Linux-arm64) TARGET=linux-arm64 ;;
  *)
    # fixme: placeholder copy
    echo "testingterm doesn't run on $(uname -s) $(uname -m)" >&2
    exit 1
    ;;
esac

ROW="$(printf '%s\n' "$TARGETS" | awk -v t="$TARGET" '$1 == t')"
if [ -z "$ROW" ]; then
  # fixme: placeholder copy
  echo "testingterm $VERSION has no build for $TARGET" >&2
  exit 1
fi
set -- $ROW
APP_FILE="$2"
APP_SHA256="$3"
RUNTIME_FILE="$5"
RUNTIME_SHA256="$6"
RUNTIME_SIZE="$7"

for tool in curl tar; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    # fixme: placeholder copy
    echo "installing testingterm needs $tool" >&2
    exit 1
  fi
done
if command -v sha256sum >/dev/null 2>&1; then CHECK="sha256sum -c -"; elif command -v shasum >/dev/null 2>&1; then CHECK="shasum -a 256 -c -"; else
  # fixme: placeholder copy
  echo "installing testingterm needs sha256sum or shasum" >&2
  exit 1
fi

DATA="${TESTINGTERM_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/testingterm}"
BIN_HOME="${XDG_BIN_HOME:-$HOME/.local/bin}"
RUNTIME="$DATA/runtimes/$NODE"
BUILD="$DATA/builds/$VERSION"

verify() {
  echo "$2  $1" | $CHECK >/dev/null 2>&1 || {
    # fixme: placeholder copy
    echo "the download was corrupted (checksum mismatch); try again" >&2
    exit 1
  }
}

unpack() {
  STAGING="$2.staging-$$"
  rm -rf "$STAGING"
  mkdir -p "$STAGING"
  tar -xzf "$1" -C "$STAGING" --strip-components 1
  rm -rf "$2"
  mv "$STAGING" "$2"
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$DATA/runtimes" "$DATA/builds"

if [ ! -x "$RUNTIME/bin/node" ]; then
  # fixme: placeholder copy
  echo "downloading node $NODE for $TARGET ($((RUNTIME_SIZE / 1000000)) MB)"
  curl -fL --retry 3 --retry-delay 2 --progress-bar "$BASE/$RUNTIME_FILE" -o "$TMP/runtime.tar.gz"
  verify "$TMP/runtime.tar.gz" "$RUNTIME_SHA256"
  unpack "$TMP/runtime.tar.gz" "$RUNTIME"
fi

# fixme: placeholder copy
echo "downloading testingterm $VERSION"
curl -fsSL --retry 3 --retry-delay 2 "$BASE/$APP_FILE" -o "$TMP/app.tar.gz"
verify "$TMP/app.tar.gz" "$APP_SHA256"
unpack "$TMP/app.tar.gz" "$BUILD"
ln -s "../../runtimes/$NODE" "$BUILD/runtime"

if [ "$(uname -s)" = Linux ] && command -v ldd >/dev/null 2>&1; then
  MISSING="$(ldd "$BUILD/runtime/bin/node" "$BUILD/engine/testingterm-engine" 2>/dev/null | awk '/not found/{print $1}' | sort -u)"
  if printf '%s\n' "$MISSING" | grep -q libatomic; then
    if [ "$(id -u)" = 0 ] && command -v apt-get >/dev/null 2>&1; then
      # fixme: placeholder copy
      echo "installing libatomic1, which node needs"
      apt-get install -y -qq libatomic1 >/dev/null 2>&1 || { apt-get update -qq >/dev/null 2>&1 && apt-get install -y -qq libatomic1 >/dev/null 2>&1; } || true
    elif [ "$(id -u)" = 0 ] && command -v apk >/dev/null 2>&1; then
      apk add -q libatomic >/dev/null 2>&1 || true
    elif [ "$(id -u)" = 0 ] && command -v dnf >/dev/null 2>&1; then
      dnf install -y -q libatomic >/dev/null 2>&1 || true
    fi
    MISSING="$(ldd "$BUILD/runtime/bin/node" "$BUILD/engine/testingterm-engine" 2>/dev/null | awk '/not found/{print $1}' | sort -u)"
  fi
  if [ -n "$MISSING" ]; then
    # fixme: placeholder copy
    echo "testingterm needs these system libraries, which are missing:" >&2
    printf '  %s\n' $MISSING >&2
    # fixme: placeholder copy
    echo "on Debian or Ubuntu: sudo apt-get install libatomic1" >&2
    exit 1
  fi
fi

"$BUILD/runtime/bin/node" "$BUILD/dist/cli/main.js" version >/dev/null

OLD="$(cat "$DATA/current" 2>/dev/null || true)"
if [ -n "$OLD" ] && [ "$OLD" != "$VERSION" ] && [ -e "$DATA/builds/$OLD/runtime" ]; then
  printf '%s' "$OLD" > "$DATA/previous.tmp" && mv "$DATA/previous.tmp" "$DATA/previous"
fi
printf '%s' "$VERSION" > "$DATA/current.tmp" && mv "$DATA/current.tmp" "$DATA/current"

mkdir -p "$BIN_HOME"
cat > "$BIN_HOME/testingterm.tmp" <<SHIM
#!/bin/sh
DATA="$DATA"
BUILD="\$DATA/builds/\$(cat "\$DATA/current" 2>/dev/null)"
if [ ! -x "\$BUILD/runtime/bin/node" ]; then
  # fixme: placeholder copy
  echo "testingterm isn't installed properly. Reinstall it: curl -fsSL https://testingterm.com/install | sh" >&2
  exit 1
fi
export TESTINGTERM_CHANNEL="\${TESTINGTERM_CHANNEL-$CHANNEL}"
exec "\$BUILD/runtime/bin/node" "\$BUILD/dist/cli/main.js" "\$@"
SHIM
chmod +x "$BIN_HOME/testingterm.tmp"
mv "$BIN_HOME/testingterm.tmp" "$BIN_HOME/testingterm"

# fixme: placeholder copy
echo "installed testingterm $VERSION ($CHANNEL)"

if [ -z "${TESTINGTERM_NO_SETUP:-}" ] && (exec </dev/tty) 2>/dev/null; then
  "$BIN_HOME/testingterm" setup --from-installer </dev/tty || true
fi

case ":$PATH:" in
  *":$BIN_HOME:"*) ;;
  *)
    # fixme: placeholder copy
    echo "add $BIN_HOME to your PATH:"
    case "${SHELL:-}" in
      */zsh) echo "  echo 'export PATH=\"$BIN_HOME:\$PATH\"' >> ~/.zshrc && exec zsh" ;;
      */bash) echo "  echo 'export PATH=\"$BIN_HOME:\$PATH\"' >> ~/.bashrc && exec bash" ;;
      *) echo "  export PATH=\"$BIN_HOME:\$PATH\"" ;;
    esac
    ;;
esac
