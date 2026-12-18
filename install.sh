#!/usr/bin/env sh
set -eu

REPO="dietmarflick/gitx"
VERSION="${GITX_VERSION:-latest}"

if [ -n "${GITX_INSTALL_DIR:-}" ]; then
    INSTALL_DIR="$GITX_INSTALL_DIR"
elif [ -n "${PREFIX:-}" ] && [ -d "$PREFIX/bin" ]; then
    # Termux / Android prefix
    INSTALL_DIR="$PREFIX/bin"
else
    INSTALL_DIR="${HOME}/.local/bin"
fi

OS="$(uname -s)"
case "$OS" in
    Linux) ;;
    *)
        echo "Error: install.sh supports Linux only (detected: $OS)." >&2
        echo "On Windows, run install.ps1 instead." >&2
        exit 1
        ;;
esac

RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
    x86_64 | amd64)
        ARCH="x64"
        ;;
    aarch64 | arm64)
        ARCH="arm64"
        ;;
    *)
        echo "Error: unsupported Linux architecture: $RAW_ARCH (supported: x86_64, aarch64)" >&2
        exit 1
        ;;
esac

ARCHIVE="gitx-linux-${ARCH}.tar.gz"
if [ "$VERSION" = "latest" ]; then
    BASE_URL="https://github.com/${REPO}/releases/latest/download"
else
    BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"
fi

DOWNLOAD_URL="${BASE_URL}/${ARCHIVE}"
CHECKSUMS_URL="${BASE_URL}/checksums.txt"

download_file() {
    url="$1"
    dest="$2"
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "$dest"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$dest" "$url"
    else
        echo "Error: either curl or wget is required to download gitx." >&2
        exit 1
    fi
}

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

echo "Downloading gitx (${VERSION}) for linux-${ARCH}..."
download_file "$DOWNLOAD_URL" "${TMP_DIR}/${ARCHIVE}"

if download_file "$CHECKSUMS_URL" "${TMP_DIR}/checksums.txt" 2>/dev/null; then
    EXPECTED="$(grep " ${ARCHIVE}\$" "${TMP_DIR}/checksums.txt" | awk '{print $1}' || true)"
    if [ -n "$EXPECTED" ]; then
        if command -v sha256sum >/dev/null 2>&1; then
            ACTUAL="$(sha256sum "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
        elif command -v shasum >/dev/null 2>&1; then
            ACTUAL="$(shasum -a 256 "${TMP_DIR}/${ARCHIVE}" | awk '{print $1}')"
        else
            ACTUAL=""
        fi
        if [ -n "$ACTUAL" ] && [ "$ACTUAL" != "$EXPECTED" ]; then
            echo "Error: SHA-256 checksum mismatch for ${ARCHIVE}" >&2
            echo "  expected: $EXPECTED" >&2
            echo "  actual:   $ACTUAL" >&2
            exit 1
        fi
        if [ -n "$ACTUAL" ]; then
            echo "Verified SHA-256 checksum."
        fi
    fi
fi

tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"
mkdir -p "$INSTALL_DIR"
install -m 0755 "${TMP_DIR}/gitx" "${INSTALL_DIR}/gitx"

echo "Installed gitx to ${INSTALL_DIR}/gitx"
"${INSTALL_DIR}/gitx" --version

if [ -n "${HOME:-}" ]; then
    CONFIG_FILE="${HOME}/.gitx.config"
    if [ ! -f "$CONFIG_FILE" ]; then
        cat <<'EOF' > "$CONFIG_FILE"
# gitx configuration (~/.gitx.config)
#
# Set to true to keep the terminal cursor off the prompt input (useful on mobile
# terminals like Pixel Terminal to avoid triggering the virtual keyboard).
hide_prompt_cursor = false
EOF
        echo "Created default config at ${CONFIG_FILE}"
    fi
fi

case ":${PATH}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        echo ""
        echo "Add ${INSTALL_DIR} to your PATH to run 'gitx' from anywhere:"
        echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
        ;;
esac
