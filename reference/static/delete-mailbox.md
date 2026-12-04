# Helper scripts (Epic 4, ticket E4-05)

The control layer deletes a mailbox by passing the domain and the
local part to a small fixed script inside the `imap` image, not to a
general delete command.

## `delete-mailbox <domain> <local_part>`

- Lives in the `imap` image at `/usr/local/bin/delete-mailbox`.
- Validates its arguments itself (the same rules as the state
  validation): the domain must be a non-empty domain name, the local
  part a non-empty local part, both without shell metacharacters,
  without a slash, and the local part must not be `..` or contain
  `..` as a path fragment.
- Refuses anything that would leave the mail folder.
- Deletes only the one directory
  `/var/mail/vhosts/<domain>/<local_part>`.

Tests run the script directly, bypassing the service.
