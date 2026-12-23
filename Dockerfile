FROM node:22-bookworm-slim AS web
WORKDIR /src/apps/web
COPY apps/web/package.json apps/web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY apps/web ./
RUN npm run build

FROM rust:1.97-bookworm AS api
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY apps/api apps/api
COPY apps/desktop/Cargo.toml apps/desktop/build.rs apps/desktop/
RUN mkdir -p apps/desktop/src && echo 'fn main() {}' > apps/desktop/src/main.rs
RUN cargo build --release --locked -p de-api && mkdir /data

FROM gcr.io/distroless/cc-debian12:nonroot
WORKDIR /app
COPY --from=api /src/target/release/de-api /app/de-api
COPY --from=web /src/apps/web/dist /app/static
COPY Databases /app/resources/Databases
COPY Templates /app/resources/Templates
COPY ThirdParty /app/resources/ThirdParty
COPY Plugins /app/resources/Plugins
COPY Snippets /app/resources/Snippets
COPY Scripts /app/resources/Scripts
COPY Test /app/resources/Test
COPY LICENSE LICENSE_PSADT LICENSE_ThirdParty /app/
COPY --from=api --chown=65532:65532 /data /data
ENV BIND=0.0.0.0:8080 DATA_DIR=/data RESOURCE_DIR=/app/resources STATIC_DIR=/app/static TMPDIR=/data
USER nonroot
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["/app/de-api", "health"]
ENTRYPOINT ["/app/de-api"]
