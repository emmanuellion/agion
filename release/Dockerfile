# Windows build of Agion from macOS/Linux, in a Linux amd64 container.
# cargo-xwin provides the MSVC CRT/SDK; NSIS produces the installer.
# llama-server.exe is cross-compiled with MinGW (separate process, no MSVC needed).
FROM --platform=linux/amd64 rust:1-bookworm

RUN apt-get update && apt-get install -y --no-install-recommends \
        clang lld llvm cmake ninja-build nasm unzip zip curl ca-certificates \
        pkg-config nsis mingw-w64 git xz-utils nodejs npm \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add x86_64-pc-windows-msvc \
    && cargo install --locked cargo-xwin \
    && npm install -g @tauri-apps/cli@2.13.0

# Evergreen WebView2 bootstrapper, used by installer.nsi only if WebView2 is absent.
RUN mkdir -p /opt/webview2 \
    && curl -fsSL -o /opt/webview2/MicrosoftEdgeWebview2Setup.exe \
       "https://go.microsoft.com/fwlink/p/?LinkId=2124703" \
    || true

ENV XWIN_ACCEPT_LICENSE=1 \
    XWIN_CACHE_DIR=/cache/xwin \
    CARGO_TARGET_DIR=/target

WORKDIR /src
