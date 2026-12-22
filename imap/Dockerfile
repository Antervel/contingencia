# imap container: Dovecot (Epic 1, ticket E1-03).
#
# Debian base pinned by tag to the release decided in docs/FINDINGS.md
# (Debian 13 "Trixie").
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
        dovecot-core \
        dovecot-imapd \
        dovecot-lmtpd \
    && rm -rf /var/lib/apt/lists/*

# Hand-written static configuration, baked into the image (the /config mount
# point belongs to the shared config volume the admin service renders into,
# technical.md section 6, so nothing static may live under it).
COPY prototype/config/dovecot/dovecot.conf /etc/dovecot/contingency/dovecot.conf

# Mailbox base directory for the passwd-file users (uid 5000, gid 5001; see
# reference/generated/dovecot/users and reference/FORMAT.md).
RUN mkdir -p /var/mail/vhosts && chown -R 5000:5001 /var/mail/vhosts

# The user database in the shared config volume is written by the admin
# service (uid/gid 9999) readable by its group only (it holds the password
# hashes); the dovecot auth user joins that group to read it (technical.md
# section 6: the readers share a group ID).
RUN groupadd --system --gid 9999 contingency \
    && usermod -aG contingency dovecot

# Fixed helper for deleting one mailbox directory (Epic 4, ticket E4-05,
# step 4). It takes a domain and a local part and validates them itself.
COPY imap/healthcheck /usr/local/bin/healthcheck
COPY imap/helper/delete-mailbox /usr/local/bin/delete-mailbox
# Fixed helper listing the mailbox directories (Epic 4, ticket E4-09): the
# admin service reports orphaned mail data from it, never deletes it.
COPY imap/helper/list-mailboxes /usr/local/bin/list-mailboxes
RUN chmod +x /usr/local/bin/delete-mailbox /usr/local/bin/list-mailboxes /usr/local/bin/healthcheck

EXPOSE 143

CMD ["dovecot", "-F", "-c", "/etc/dovecot/contingency/dovecot.conf"]
