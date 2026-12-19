# E5-01: Install-time configuration and secrets

**Epic:** E5 (Hardening and packaging)
**Size:** M
**Depends on:** Epic 4 closed (tag `e4-complete`) and `epic-5-hardening/INPUTS.md` present
**Hypotheses covered:** P8 (first part)

## Context

The earlier epics introduced install-time settings one at a time, each in its own place: the name of the internal mailbox domain `L` (E1, E4-01), the Compose project name (E4-01), the Docker socket's group number (E4-01), the published address of the admin interface (E4-01), the initial administrator password as a secret file (E4-11), the trusted proxy address for webmail (E3-02), the default language and message size limit (E3-10), the mail TLS certificate (E1, E5-04), and the image tags (E1-13). They are scattered across Compose files, environment variables, configuration files and documents.

An installer needs **one list**, with defaults, explanations, validation and a clear separation between what can be changed later and what cannot. This ticket builds that list as a single configuration file template and defines how secrets are handled. Without it, every installation is a treasure hunt, and a typo in one value fails somewhere unrelated, hours later.

## What to do

1. **Build the inventory.** Read `epic-5-hardening/INPUTS.md` and the findings of Epics 1 to 4, and list **every** value an installer may or must set. For each: name, meaning in one sentence, which container or file uses it, default, allowed values, whether it is **required**, whether it can be **changed after install**, and the effect of a wrong value. Save the table in `docs/FINDINGS-E5.md`. Expected entries (check against the real findings): project name; the internal mailbox domain `L`; the appliance's public host name; the address of `main` (set in the admin interface at first run, not here, record that); the addresses and ports to publish for mail, webmail and the admin interface; the Docker socket group number; the trusted address of the web terminator; the image tag or release version to run; the paths of the certificate and key; the language; the message size limit; the time zone; resource limits; the path or name of the initial administrator password secret.
2. **Separate the kinds of settings.** Three groups, in three clearly marked sections of the template:
   - **Required, fixed after install:** `L`, the project name, the selector choice if it is made here. (Changing them later needs a migration, described in the operator guide. The template says so next to each one.)
   - **Required, changeable:** host names, bind addresses, certificate paths, the trusted terminator address, the limits.
   - **Optional, with safe defaults:** language, resource limits, log limits, time zone.
3. Write `install/.env.example`: every variable, grouped, each with a comment (what it is, example, what happens if wrong, whether it can change later). Use **obviously fake example values** that cannot work by accident (reserved example domains and addresses). No real value anywhere.
4. **One source of truth.** Check that **no setting is defined in two places**. If the message size limit appears in the webmail configuration, the mail server settings and the terminator notes, derive them from the one variable (or document that the installer must set three places, if derivation is not possible, and have the verification script check that they agree). List every place each value reaches in the findings table.
5. **Validation.** Write a **validation step** (a script function that `preflight.sh` and `install.sh` will call, E5-08) that checks the file **before** anything starts: required values present; names valid (the same rules as the state layer, for `L` and host names); addresses well-formed; ports numeric and not conflicting; paths exist and are readable; the certificate matches its key and the host name and is not expired (check the dates and the subject); the group number is numeric; the terminator address is an address, not a name or a range wider than intended (a warning for broad ranges); the tag or version is pinned (not `latest`); values that are **fixed after install** are not being changed on an existing installation (the script compares with what the running stack reports and refuses). Every failure message names the variable and says how to fix it.
6. **Secrets.** Decide, document and test:
   - the **initial administrator password** is given as a **file** (Compose's file-based secret mechanism), not as an environment variable value, with owner-only permissions on the host; after first start the installer is told to **delete the file** (the password is hashed into the state, and the secret file is no longer needed);
   - the **certificate private key** is mounted read-only into `mta` only;
   - **no secret appears** in the environment file, the Compose files, the container inspection output, the process lists, the logs or the image layers. A test inspects each of these (`docker inspect`, `docker compose config`, environment of each container, the process list of each container) for the sentinel values used in the test installation;
   - the file permissions of the environment file and of secret files (owner-only) are **checked by the validation step**, which warns if they are readable by others.
7. **Compose integration.** The Compose files read the settings from the environment file only (no values hard-coded), fail early with a clear message when a required one is missing (use Compose's required-variable syntax), and pass each container **only the variables it uses**. Check with `docker compose config` and with the environment of each running container.
8. **Prototype settings must not leak into production.** List every prototype-only setting from the earlier epics (the published test ports, the test profile, the prototype config mounts, the throwaway keys and passwords, the test DNS, the sink) and confirm that **none** is reachable from the production configuration. This list is also used by E5-02.
9. **Changing a setting after install.** For each "changeable" setting, record the procedure: what to edit, what to restart, how to verify, and what the status page shows. Test three of them on a running installation (a certificate path, the terminator address, the message limit).

## Acceptance criteria

- The inventory table is complete and each entry is traceable to the epic where it came from.
- `install/.env.example` lists every variable with comments, and **a copy of it with only the required values filled in** passes validation and starts the stack (on the test host).
- Validation rejects each of these, with a message naming the variable: a missing required value; an invalid name for `L`; a port in use; an unreadable certificate; a certificate for another host name; an expired certificate; a certificate that does not match its key; a non-numeric group number; an unpinned image tag; a changed fixed value on an existing installation; a world-readable secret file.
- No value is defined in two places without a recorded reason and a check that they agree.
- The secret-leak inspection (step 6) finds nothing.
- The three post-install changes in step 9 work as documented.
- Evidence in `docs/evidence/E5-01/`.

## How to test

```
cp install/.env.example /tmp/test.env && edit only the required values
install/preflight.sh --env /tmp/test.env --only-config        # validation part (full script is E5-08)
# Each failure case: break one value, run again, expect the named error

docker compose --env-file /tmp/test.env -f compose.release.yaml config > /tmp/rendered.yml
grep -n -i 'password\|secret\|PRIVATE KEY' /tmp/rendered.yml
for c in mta imap dkim webmail admin; do docker compose exec $c env | sort; done > /tmp/envs.txt
grep -n 'SENTINEL' /tmp/envs.txt /tmp/rendered.yml     # nothing
```

## Notes and pitfalls

- Environment variables are readable by anyone who can inspect the container. Treat them as **public inside the host**. Secrets go in files.
- A default that "works in the lab" (`127.0.0.1`, the prototype project name) can make a production install silently listen on the wrong address. Where a wrong default is dangerous, **do not provide one**: make the value required.
- Do not ask the installer for a value the product could derive (for example, the Docker socket's group number can be detected by the readiness check in E5-08, which suggests it).
- The environment file will be copied around by humans (email, tickets). The comments must warn against pasting it with secrets, and the file must never contain any.

## Outputs

`install/.env.example`, the validation function, the inventory table, the secrets design, the post-install change procedures, evidence in `docs/evidence/E5-01/`.
