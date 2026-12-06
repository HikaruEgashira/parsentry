# parsentry v4: Bun web UI + Rust worker + TLC in one image.
FROM rust:1-bookworm AS worker
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY worker worker
RUN cargo build --release --locked -p parsentry

FROM oven/bun:1-debian
RUN apt-get update \
 && apt-get install -y --no-install-recommends git ca-certificates curl openjdk-17-jre-headless poppler-utils \
 && rm -rf /var/lib/apt/lists/*
COPY --from=worker /src/target/release/parsentry /usr/local/bin/parsentry
ENV PARSENTRY_TLA2TOOLS=/opt/tla2tools.jar
RUN curl -fsSL --proto '=https' -o /opt/tla2tools.jar https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar \
 && echo "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88  /opt/tla2tools.jar" | sha256sum -c -
WORKDIR /app
COPY web /app
ENV NODE_ENV=production PARSENTRY_HOST=0.0.0.0 PARSENTRY_PORT=8765 PARSENTRY_DATA=/data
RUN mkdir -p /data && chown bun:bun /data
VOLUME /data
EXPOSE 8765
USER bun
ENTRYPOINT ["bun", "src/server.ts"]
