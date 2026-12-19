# E4-12: Domains pages

**Epic:** E4 (Admin service and interface)
**Layer:** Interface
**Size:** L
**Depends on:** E4-11, E4-08
**Hypotheses covered:** A4, A6, A7, A9

## Context

Domains are what the client cares about first: "make the backup accept mail for `client.com`". A domain in this product means several things at once (a backup mail route, a signing key, DNS records to publish, an optional catch-all, and a group of mailboxes), and the administrator should see it as **one thing** with a few clear actions. This ticket builds the pages for domains (PRD FR-4 to FR-7, FR-14) on top of the apply pipeline.

Three actions have consequences that must be **impossible to trigger by accident**: adding a domain (a key is created that must be published in DNS), deleting a domain (stored mail and the key are destroyed), and anything that touches the key.

## What to do

### Part A: The list and the details

1. **Domain list.** One row per domain: name, enabled or disabled, number of mailboxes, whether the catch-all is on, key status (present, **missing**, shown prominently), and the date of the last change if known. Empty state: a short explanation and the "add domain" action.
2. **Domain details page.** Everything about one domain on one page: its status, the mailboxes summary with a link to the mailboxes page (E4-13), the catch-all state, the **DNS records section** (see Part C), and the actions (disable or enable, change catch-all, delete).

### Part B: Add

3. **Add domain form**: the domain name, and optionally the catch-all with its password. Validation (E4-02) with clear messages, including the specific ones for a name that equals `L`, ends in `.invalid`, or already exists.
4. Before applying, a **confirmation page** shows the plan summary in plain language: "A signing key will be created for `client.com`. The mail server will accept mail for it and keep it until `main` is back. Nothing is changed in DNS: you will be shown the records to publish." The administrator confirms.
5. The apply creates the key (E4-08), signs it into the configuration, reloads, verifies, and commits. The page then shows the **progress** and, on success, goes to the domain page **with the DNS section expanded** and a short "next steps" box: publish the DKIM record; add the appliance to SPF; check the DMARC record; set the MX priority (text from E2-10).
6. A failed apply shows the readable cause and says plainly that **nothing was changed** (rolled back) or, in the dangerous case, that the system needs **repair** and links to the status page.

### Part C: The DNS records

7. The **DNS section** of a domain, always available, shows the texts produced by the renderer (E4-04) from E2-10: the DKIM record (name, type, value as one string, value split in 255-character pieces, suggested TTL), the SPF instruction (with the warning to **add to**, never replace, an existing record), the DMARC instruction (leave an existing record alone), and the checklist of other DNS items (reverse DNS, MX priorities). It must be **copy-friendly** (each value in a separate box with a copy button that works without external scripts, or a selectable field).
8. The page says what it **cannot** know: whether the records are published. (The DNS check button is out of scope; if the epic owner decides to include it, it is a separate small ticket.) It shows the selector in use and the rule that it must differ from `main`'s.
9. If the **key is missing** for a domain (E4-09), the section shows a prominent warning instead of a record: "The signing key for this domain is missing. Mail from this domain cannot be signed." and the **"create a new key" action**, which opens a confirmation explaining that the existing DNS record will no longer match and **must be replaced**, and requires typing the domain name to proceed. This is the only action that can create a key for an existing domain (the "confirm replace" operation of E4-08).

### Part D: Modify and delete

10. **Enable or disable**: the plan summary explains the effect (for a disabled domain, per `FORMAT.md`: for example, it stops accepting mail, or keeps queued mail), taken from the specification text, and the stored mailboxes are kept.
11. **Catch-all**: turning it **on** asks for the catch-all mailbox's password (with the generate button) and explains: "mail sent to addresses that have no mailbox will be copied into this mailbox"; turning it **off** shows the **destructive** effect (the catch-all mailbox and its stored mail are deleted) and requires confirmation; **changing its password** is a separate small form.
12. **Delete a domain**: a confirmation page that lists exactly what will be destroyed: the number of mailboxes, the catch-all mailbox if any, the **stored mail** in them (the sizes if available without a new feature; if not, the count of mailboxes), and the signing key (and that the DNS record should then be removed by a human). The administrator must **type the domain name** to confirm. The apply order is the removal order of E4-06.
13. **After a deletion**: a message lists what was deleted and any warning (pending mail deletions, E4-08), and reminds the administrator to remove the DNS records.
14. No **rename**. The page explains that a domain cannot be renamed and the way (add the new one, move the mailboxes, delete the old one).

### Part E: General behavior

15. Every action: **token protected**, shows a **plan summary** before applying when the effect is more than trivial, shows the **progress** while applying (polling the progress structure from E4-07), and shows the **result** page in the same style (applied and verified with the coverage statement; nothing to do; failed and rolled back; failed and needs repair; busy).
16. The result of an apply **survives a page refresh** (it is kept in the journal, E4-09, and shown again from there, not lost when the page is reloaded).
17. If an apply is already running (from another browser), the action is **refused** with the busy message.
18. Domain names in every URL and every message are shown **escaped**, and a name containing characters that should never exist (impossible through the validation) cannot break a page (test by feeding a hand-edited state through the loader's error path and the pages).

## Acceptance criteria

- **A4, A6, A7 (part) PASS** through the interface: add, enable and disable, catch-all on and off and password change, and delete all work end to end on the real stack, each ends **verified**, and the keys of untouched domains do not change (checksums).
- After adding `third.test` through the page, a mailbox can be added (E4-13) and mail flows for it (copy made, signing works), with **no manual step**.
- The DNS section shows the texts exactly as in `reference/dns-output/` (compared byte for byte in a test for the fixture domains).
- The missing-key warning appears when a key folder is removed, and the only way to create a key is the confirmed action.
- Deleting a domain requires typing its name, lists its destructive effects, and removes everything (files, key, stored mail) shown by comparing file lists before and after.
- A failed add (injected) leaves **no key folder**, no domain, and the previous behavior intact.
- Every action works only with a session and a valid token.
- **A9 (part)**: injection attempts in the domain name field (`;`, `$()`, newline, `../`, very long, Unicode look-alikes) are rejected by validation and cause no command to run (the fake control layer records zero calls).
- Evidence in `docs/evidence/E4-12/`.

## How to test

```
# Browser flows on the real stack (also in the E4-15 scenarios)
#  add third.test -> DNS section -> add a mailbox -> send a message to it on port 25 -> read it in webmail
#  disable / enable, catch-all on / off, delete

# Compare the DNS text
cargo test web::domains::dns_text_matches_reference

# Key folder removal -> warning
docker compose exec admin rm -r /data/keys/third.test      # test only
# reload the domain page: the warning, and the confirmed action
```

## Notes and pitfalls

- A confirmation that does not **say what will happen** is a decoration. Every confirmation lists the effects, concretely, from the plan summary.
- The page must never display the key material or the password hashes. The DNS text contains only the **public** part.
- A domain with **no mailboxes** is valid and common (a domain added first). Make sure every page handles it.
- Do not make "delete" a one-click action anywhere, including in lists or toolbars.
- The apply may take several seconds (restarting the signer). Do not leave the user at a blank page: show the progress, and make the result page the target of the redirect.

## Outputs

Domain pages, templates and routes, DNS section, evidence in `docs/evidence/E4-12/`.
