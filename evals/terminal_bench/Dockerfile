# Construit agion-eval pour Linux, avec tout ce qu'il lui faut pour tourner dans l'image d'une tâche.
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev patchelf file \
    && rm -rf /var/lib/apt/lists/*
