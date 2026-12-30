FROM docker.io/library/ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd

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
