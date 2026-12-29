# The "clean host" of the E5-06 restore drill (test only): a Linux host with its
# own Docker engine (Docker in Docker) and nothing of the appliance but what a
# restore brings: the release images (loaded), the release files, the settings
# file and the backup. It also has the tools of the scenario suite (python3,
# curl), the tools of restore.sh (GNU coreutils, gpg), and those of the
# disk-full tests (losetup, mkfs.ext4).
#
# Ticket E5-07 tests the supported Docker versions on it: DIND is the engine's
# version, COMPOSE the Compose plugin's (empty: the one the docker image
# ships). The Compose binary comes from Docker's own image of it.
ARG DIND=28.3.3
ARG COMPOSE=
FROM docker/compose-bin:v${COMPOSE:-2.39.1} AS compose
FROM docker:${DIND}-dind
ARG COMPOSE=
RUN apk add --no-cache python3 curl coreutils gnupg util-linux e2fsprogs findutils
COPY --from=compose /docker-compose /tmp/docker-compose
RUN if [ -n "$COMPOSE" ]; then mv /tmp/docker-compose /usr/local/libexec/docker/cli-plugins/docker-compose; \
    else rm /tmp/docker-compose; fi
