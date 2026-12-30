FROM docker.io/library/debian:13@sha256:db311a288aef4e4e0a3c2c1de9a948150774c7a16ac449fc117c899faff8902c

# lists catatonit because Podman needs it for pods and only recommends the package
RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install --yes --no-install-recommends \
        ca-certificates catatonit crun curl dbus iproute2 iptables netavark nftables podman polkitd \
        procps systemd systemd-sysv \
    && rm -rf /var/lib/apt/lists/*

COPY storage.conf /etc/containers/storage.conf
COPY containers.conf /etc/containers/containers.conf
COPY root-slice.conf /etc/systemd/system/-.slice.d/root-slice.conf
COPY leak-counter.nft public-address.nft /etc/jacktv-test/

VOLUME /var/lib/containers
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
