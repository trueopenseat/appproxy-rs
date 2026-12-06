# syntax=docker/dockerfile:1
#
# The image of appproxyd, and of the operator that deploys it.
#
# The engine is a git dependency on a private repository, so a build needs a
# token. Pass it as a secret, never as a build argument, so that it stays out
# of the image and out of the build history:
#
#   docker build --secret id=github_token,env=GITHUB_TOKEN -t appproxy:0.1.0 .
#
# Once containerproxy is published on crates.io the token is not needed.
# The toolchain is the one rust-toolchain.toml pins.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
ARG FEATURES="docker,kubernetes,sqlite"
RUN --mount=type=secret,id=github_token \
    set -eu; \
    if [ -f /run/secrets/github_token ]; then \
        export GIT_CONFIG_COUNT=1; \
        export GIT_CONFIG_KEY_0="url.https://x-access-token:$(cat /run/secrets/github_token)@github.com/.insteadOf"; \
        export GIT_CONFIG_VALUE_0="https://github.com/"; \
    fi; \
    CARGO_NET_GIT_FETCH_WITH_CLI=true \
    cargo build --release --locked --no-default-features --features "$FEATURES" \
        --bin appproxyd --bin appproxy-operator

FROM debian:bookworm-slim
# The certificates of the public web, for an OpenID Connect provider that is
# reached over HTTPS.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /var/lib/appproxy appproxy
COPY --from=build /src/target/release/appproxyd /usr/local/bin/appproxyd
COPY --from=build /src/target/release/appproxy-operator /usr/local/bin/appproxy-operator
USER 10001
EXPOSE 8080
ENTRYPOINT ["appproxyd"]
CMD ["serve", "--config", "/etc/appproxy/application.yml"]
