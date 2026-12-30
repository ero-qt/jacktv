FROM docker.io/library/debian:13@sha256:db311a288aef4e4e0a3c2c1de9a948150774c7a16ac449fc117c899faff8902c

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install --yes --no-install-recommends \
        iproute2 nftables python3 wireguard-tools \
    && rm -rf /var/lib/apt/lists/*

COPY vpn-server.nft echo-server.py forwarded-for-server.py /etc/jacktv-test/
