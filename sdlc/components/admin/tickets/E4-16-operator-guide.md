# E4-16: Operator guide

**Epic:** E4 (Admin service and interface)
**Layer:** Integration
**Size:** S
**Depends on:** E4-13, E4-14
**Hypotheses covered:** none (deliverable ticket)

## Context

The administrator of this appliance is a person at the client, not necessarily an email specialist. They will run it rarely (when something changes in the company, or when `main` has a problem), and probably years after the installation. A clear guide is part of the product. It must be written from what the interface and the system **actually** do, and **tested on a person**.

This guide is for the **administrator**. It is separate from the installer reference (Epic 5) and the webmail user guide (E3-12).

## What to do

1. Write `docs/OPERATOR-GUIDE.md` with these sections. Every statement is checked against the running product, and every screen name and button label matches the interface.
   1. **What the appliance does, in five lines**, and what it does **not** do (it is not the main mail server; it does not sync with it; it does not filter spam or viruses).
   2. **First start:** where to find the setup code (or how the installer set the initial password), the fields of the setup page and what to enter, with the warnings about the selector and about `main`'s address.
   3. **Adding a domain:** the steps, what the appliance does, and **what you must do afterwards in DNS**, with the records shown on the domain page (explained: the DKIM record, the SPF change with the warning to add and not replace, the DMARC note, the MX priority). A short "how do I know it works" section.
   4. **Adding and managing mailboxes:** one at a time, and in bulk. The **bulk format** with examples (a simple one, one with a comma in a password, one that keeps existing passwords, a mistake and what the error message looks like). The two modes (add and update only, versus replace the whole list), and a clear warning about deleting. How to start from the current list.
   5. **Passwords:** the rules, the generate button, that a generated password is shown **once**, and that passwords can never be read back (only reset). The warning about **accented characters** if the Unicode finding of E4-03 requires one.
   6. **The catch-all:** what it is, when to use it, what it does to unknown addresses, how to turn it on and off.
   7. **Deleting:** a mailbox, a domain; what is destroyed; that it cannot be undone; the DNS records to remove afterwards.
   8. **Settings:** each one, in plain words, with the effect of a wrong value, and which are fixed after installation and why (`L`, the selector).
   9. **The status page:** how to read it, each condition and exactly what to do (the table from E4-14: inconsistent, invalid file, drift, missing key, orphaned data, pending deletions, Docker unreachable, apply running). When to flush the queue (when `main` is back). When to use **re-apply**.
   10. **What happens when a change fails:** "rolled back" explained (nothing changed), "needs repair" explained (what to press), what to send to support (the error code and the last journal lines).
   11. **Emergency procedures for the installer or a technical person:** where the state files are; how to **hand-edit** `mail.toml` and press re-apply (with the rules: valid format, what the error messages mean, the helper check command from E4-02); how to see the journal; how to view the queue with the mail server's own tools; how to delete orphaned mail data deliberately; how to replace a lost key (and update DNS); how to restart a component from the command line.
   12. **Backups and restore:** what to back up (the **config volume** for the state and the **keys volume**, which together define the appliance; the **mail volume** holds the stored mail copies; the **queue volume** holds mail waiting for `main`), what **not** to bother with (the generated files, which are rebuilt; the webmail database, which can be lost), and how to **restore** onto a new host (restore the volumes, start the stack, and the service reconciles). **Test this restore procedure** on a clean machine as part of this ticket, and record any step that was missing.
   13. **Upgrading `admin`:** replace the image by a new pinned version, what is preserved, what to check afterwards.
   14. **Security notes:** the administrator password; that the admin interface must stay on the internal network; that the service can control the other containers (it is the most powerful part of the appliance); the advice on who may reach it.
   15. **Troubleshooting table:** symptom, likely cause, what to check. At least: cannot log in (password, throttling wait); setup code lost (restart the container and read the log); a domain was added but mail does not arrive (MX not changed, a human matter); mail is sent but fails DKIM at the recipient (DNS record not published or wrong selector); a bulk edit shows errors (the line numbers); apply keeps failing (look at the status page, the journal and the container logs); the page says Docker unreachable.
2. **Test the guide** with a person who did not write it and is not a mail specialist. On a clean machine started from empty, they follow **only** the guide to: complete first-run setup; add a domain and a mailbox; add 10 mailboxes in bulk with one deliberate mistake; fix it; change a password; read the status page; and recover from one induced problem (for example, a stopped component or a drift). Record where they hesitated or made an error, fix the guide, and repeat until there are none.
3. Test the **emergency chapter** with a technical person: hand-edit `mail.toml` to add a mailbox and re-apply; recover from an invalid hand edit; restore from a backup onto a clean machine.
4. Each command and value in the guide is **run or checked**. The last line of the document states the version and the date of the check.

## Acceptance criteria

- `docs/OPERATOR-GUIDE.md` contains all fifteen sections, and every button label and page name matches the interface.
- The observed test with a non-specialist completed all tasks using only the guide, with hesitation points recorded and fixed.
- The emergency procedures were followed successfully by a technical person, including the restore on a clean machine.
- The bulk format examples in the guide **parse** correctly with the real parser (the examples are test fixtures, run by a test, so the guide cannot drift from the code).
- The version and date of the check are in the document.

## How to test

```
# The guide's own examples as tests
cargo test web::mailboxes::guide_examples        # reads the example blocks from the guide and parses them

# Restore test
docker compose down
# restore the config and keys volumes from the backup onto a fresh host (or fresh volumes)
docker compose up -d
# the status page shows reconcile and then "No problems found"
```

## Notes and pitfalls

- Write for a person under stress during an outage. Short sentences, one action per step, the **result** to expect after each step.
- Do not use internal names (container names, file formats) in the main chapters. They belong to the emergency chapter.
- Do not promise what the product does not do (it does not synchronize with `main`, it does not check DNS). Say plainly what the administrator has to check.
- If a screen is hard to explain, that is a defect in the screen. Report it to the owner of the page and, if it is cheap, fix the page rather than explain it.

## Outputs

`docs/OPERATOR-GUIDE.md`, test records in `docs/FINDINGS-E4.md`, the guide examples as test fixtures.
