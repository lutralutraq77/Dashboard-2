# The image of the dashboard. compose.yaml builds it: docker compose up -d --build
FROM ubuntu:24.04 AS build
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends ca-certificates gcc libc6-dev libpam0g-dev make
COPY --from=rust:1-slim /usr/local/cargo /usr/local/cargo
COPY --from=rust:1-slim /usr/local/rustup /usr/local/rustup
ENV PATH=/usr/local/cargo/bin:$PATH RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target \
  cargo build --release --locked --package mainlib && cp target/release/mainlib /mainlib

FROM ubuntu:24.04
# systemctl, journalctl and docker only talk to the server from here; nothing of them runs inside.
# The last line is for who may use sudo, which server this is, and its journal.
RUN apt-get update -qq \
  && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends ca-certificates curl sudo systemd \
  && rm -rf /var/lib/apt/lists/* /etc/sudoers /etc/sudoers.d /etc/machine-id /etc/os-release /var/log/journal \
  && mkdir -p /usr/local/lib/mainlib /host \
  && touch /usr/local/lib/mainlib/container \
  && ln -s /host/etc/sudoers /host/etc/sudoers.d /host/etc/machine-id /host/etc/os-release /etc/ \
  && ln -s /host/var/log/journal /var/log/journal
COPY --from=docker:29-cli /usr/local/bin/docker /usr/bin/docker
COPY install/container/pam /etc/pam.d/mainlib
COPY install/config.example.yaml install/services.example.yaml install/container/start.sh install/container/healthy.sh /usr/local/lib/mainlib/
COPY --from=build /mainlib /usr/local/bin/mainlib
HEALTHCHECK --interval=30s --start-period=30s --start-interval=1s CMD ["bash", "/usr/local/lib/mainlib/healthy.sh"]
CMD ["bash", "/usr/local/lib/mainlib/start.sh"]
