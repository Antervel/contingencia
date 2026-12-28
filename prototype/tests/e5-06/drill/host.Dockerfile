# The "clean host" of the E5-06 restore drill (test only): a Linux host with its
# own Docker engine (Docker in Docker) and nothing of the appliance but what a
# restore brings: the release images (loaded), the release files, the settings
# file and the backup. It also has the tools of the scenario suite (python3,
# curl), the tools of restore.sh (GNU coreutils, gpg), and those of the
# disk-full tests (losetup, mkfs.ext4).
FROM docker:28.3.3-dind
RUN apk add --no-cache python3 curl coreutils gnupg util-linux e2fsprogs findutils
