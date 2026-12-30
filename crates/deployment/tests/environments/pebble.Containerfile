FROM ghcr.io/letsencrypt/pebble:2.10.3@sha256:0c81f05db371f436c97fb894bd6d2ab8fc9c8e2ce40f8bef8a8e15941bcd75ef

COPY pebble-config.json /etc/pebble/config.json

# turns off Pebble's random wait of up to 5 seconds before each validation
ENV PEBBLE_VA_NOSLEEP=1
CMD ["-config", "/etc/pebble/config.json"]
