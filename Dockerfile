# syntax=docker/dockerfile:1

# Frontend assets: public/build/
FROM node:26-trixie-slim AS assets
WORKDIR /app
COPY package.json package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY vite.config.ts tsconfig.json components.json ./
COPY resources ./resources
COPY public ./public
RUN npm run build

# Release binary. Cache mounts keep the registry and compiled dependencies between builds.
FROM rust:1.100-slim-trixie AS binary
WORKDIR /app
ENV CARGO_BUILD_BUILD_DIR=/app/target \
    CARGO_PROFILE_RELEASE_STRIP=symbols
COPY Cargo.toml Cargo.lock build.rs ./
COPY .cargo ./.cargo
COPY database ./database
COPY src ./src
# The API reference is compiled into the binary.
COPY resources/openapi.json ./resources/openapi.json
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked \
    && cp target/release/uppybase /usr/local/bin/uppybase

FROM debian:trixie-slim AS runtime
# Backups run pg_dump, which must not be older than the server. Trixie ships PostgreSQL 17 while
# compose.yaml runs 18, so the client tools come from the PostgreSQL project's own repository.
# The upgrade brings fixes that are newer than the base image.
RUN apt-get update \
    && apt-get upgrade -y \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && install -d /usr/share/postgresql-common/pgdg \
    && curl -fsSL -o /usr/share/postgresql-common/pgdg/apt.postgresql.org.asc \
        https://www.postgresql.org/media/keys/ACCC4CF8.asc \
    && echo "deb [signed-by=/usr/share/postgresql-common/pgdg/apt.postgresql.org.asc] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main" \
        > /etc/apt/sources.list.d/pgdg.list \
    && apt-get update \
    && apt-get install -y --no-install-recommends postgresql-client-18 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --user-group --home-dir /app --no-create-home uppybase
WORKDIR /app
COPY --from=binary /usr/local/bin/uppybase /usr/local/bin/uppybase
COPY --chown=uppybase:uppybase storage ./storage
COPY resources/views ./resources/views
COPY public ./public
COPY --from=assets /app/public/build ./public/build
USER uppybase
ENV APP_NAME=uppybase \
    APP_ENV=production \
    APP_DEBUG=false \
    LOG_CHANNEL=stderr \
    INERTIA_SSR=false \
    SERVER_HOST=0.0.0.0 \
    SERVER_PORT=8000
EXPOSE 8000
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8000/up || exit 1
ENTRYPOINT ["uppybase"]
