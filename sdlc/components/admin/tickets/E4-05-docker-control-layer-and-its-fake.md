# E4-05: Docker control layer and its fake

**Epic:** E4 (Admin service and interface)
**Layer:** Control
**Size:** L
**Depends on:** E4-01
**Hypotheses covered:** A3, A9 (part)

## Context

With the Docker socket, the admin service can do anything on the host. That is exactly why this layer must be **small, strict and boring**. It is the only code allowed to talk to the socket, and it exposes to the rest of the program **only a fixed list of named operations**, never "run this text".

Two things follow from that design:

1. **Safety.** Anything that comes from a user (a domain name, an address) can reach a container only as a **validated value** passed as a separate argument or on standard input. There is no shell, no string joining, and no way to name a command that is not on the list.
2. **Testability.** The apply pipeline (E4-06 to E4-09) has many failure paths that are hard to produce with real containers. The layer is therefore an **interface** with two implementations: the real one, and a **fake** that can be told to fail at any step.

## What to do

### Part A: The interface

1. Define the interface of the control layer. It offers these kinds of operations, each as a separate typed function:
   - **run a known command** in a service's container and get back its exit code, its standard output and its standard error (each limited in size), or a failure (timeout, container missing, container not running);
   - **restart** a service's container, optionally waiting until it is healthy, with a time limit;
   - **inspect health and state** of a service: running or not, healthy or not, restart count, start time, image identity and the labels of the image (commit and build time);
   - **read the recent logs** of a service: the last N lines, optionally since a time, with a size limit;
   - **check that all expected services exist** (used at startup and on the status page).
2. Services are identified by an **enumeration of the known Compose services** (`mta`, `imap`, `dkim`, `webmail`, and `admin` itself for inspection only). Operations that are not valid for a service (for example, running a command in `webmail`) are **rejected by the type system or at the start of the call**. Only restart and inspection are allowed for `webmail`.
3. Define the **list of known commands** as an enumeration, one entry per command, built from the apply sequence tables of Epics 1 and 2. For each entry, the program, the fixed arguments, the places where validated values go, whether standard input is used, the timeout, and the maximum output size are written **once**, in one file. Expected entries (adjust to the real sequence tables):
   - in `mta`: check the configuration; reload; query a table for one or several keys; print the effective value of a setting; list the queue in machine-readable form; flush the queue;
   - in `imap`: reload; look up a user (one or several names); test authentication for a user with the password given on **standard input**; delete a mailbox directory through a **fixed helper** (see below); list mailbox directories for the orphan check;
   - in `dkim`: run the key generator for a domain; print the loaded domains (or read what E2-09 chose); the offline signing probe from E2-09.
4. **Helper scripts instead of free-form deletion.** Deleting stored mail is the most dangerous operation in the product. Rather than passing a path to a general delete command, add a **small fixed script inside the `imap` image** that takes a domain and a local part, **validates them itself again** (the same rules, independent of this service), refuses anything that would leave the mail folder, and deletes only the one mailbox directory. The same approach applies to key generation in `dkim` if the generator needs a wrapper. These scripts are added to the images' sources in the repository (they are part of the product's images, and the CI builds them), documented in `reference/static/`, and tested here. Record every change to another image that this ticket requires.
5. **No shell.** Every command is a list of separate arguments, executed directly in the container. A test must prove that a value containing shell characters (`;`, `$()`, backticks, quotes, newlines, `&&`, `|`, `../`) arrives in the container as **one literal argument** and causes nothing else to run. The values are in addition rejected by validation long before, but this layer does not rely on that.

### Part B: The real implementation

6. Implement it with the Docker API client library named in `technical.md`. It finds containers by the **Compose project and service labels**, never by a fixed container name (names depend on the project name).
7. Command execution must:
   - create and start an execution in the container, **without** a terminal, with the arguments list, attach to the output, and give **standard input** when the command needs it (and close it afterwards);
   - read the **exit code** after the command ends (this is a separate call after the output ends, and must be handled correctly);
   - enforce the **timeout** by cancelling the wait and recording that the command may still be running (record what the layer does about it);
   - **cap the output** and say that it was cut;
   - never put a secret in the arguments, in the environment, or in the log.
8. Handle **errors with meaning**: the socket is missing or not readable; the daemon refuses; the container is not running; the container is restarting; the command does not exist in the container; the command timed out; the output was cut. Each has its own error variant and a readable message for the interface, and a technical message for the log.
9. Retries: **only** for a failed connection to the socket, a small fixed number of times with a short delay. **Never** retry a command that may have run.
10. At startup, check that the socket answers, that every required service exists and is running (the services may still be starting; use a wait with a limit), and report each problem.

### Part C: The fake

11. Implement the fake as an in-memory version of the interface. It must be able to:
    - record every call (service, command, arguments, whether standard input was given, but not the content of secrets);
    - return **scripted results**: success, a given exit code and output, a timeout, a missing container;
    - **inject a failure at the Nth call, or at the first call of a named command, or after a named step**, so tests can simulate a failure at any point of the apply pipeline;
    - simulate the **state of a service** (running, unhealthy, restarting) and **delays**;
    - keep a simple model of the files in the config volume for the tests of E4-07 to E4-09 if needed.
12. Write the interface's **contract tests**: a single test suite that runs against **both** implementations (the real one against the prototype stack, the fake with scripted answers), so the fake cannot drift from the real behavior.

## Acceptance criteria

- **A3 PASS:** with the prototype stack running, every command on the known list runs through the real implementation and returns the exit code and output expected (evidence in `docs/evidence/E4-05/`). Restart waits for health. Logs are read. Health is reported.
- The list of known commands is in **one file**, and a test fails if code elsewhere constructs a container command in any other way (for example by a search of the source for the control layer's lower-level calls outside the layer's folder).
- Values with shell characters arrive as one argument and cause no other effect, shown in the real stack by a command that echoes its arguments, and by a check that no side effect (a marker file) was created.
- Standard input works, shown with the authentication test from E4-03, and a secret **does not appear** in the container's process list while the command runs (check with the process list during a deliberately slowed command).
- The helper script for deleting a mailbox refuses an argument that would leave the mail folder (`..`, a slash, an empty value, a name that is not a valid domain or local part), and deletes only the intended directory in the normal case. The same tests are run on the script **directly**, bypassing the service.
- Timeouts and cut output are demonstrated.
- The contract tests pass for both implementations.
- The failure-injection facility of the fake is demonstrated by a test that fails at the second call of a named command.

## How to test

```
cd admin
cargo test docker::fake               # the fake
cargo test --features integration docker::contract -- --nocapture    # real stack required

# Helper script, directly
docker compose exec imap /usr/local/bin/delete-mailbox client.test ../../etc      # must refuse
docker compose exec imap /usr/local/bin/delete-mailbox client.test dave           # deletes one directory

# Process list while a command runs
docker compose exec imap ps aux | grep -i doveadm
```

## Notes and pitfalls

- The most common bug in exec-style APIs is **reading the output but not the exit code**. A command that failed then looks like it succeeded. The contract tests check the exit code of a command that is known to fail.
- Output of a command arrives in a **multiplexed format** (standard output and standard error in one stream). Test that the two are separated correctly and that large outputs are not truncated except at the cap.
- A timeout does not stop the command inside the container. Record what happens, and make sure the commands on the list are safe to leave running (none of the known commands is one that must not be interrupted halfway).
- Do not give `webmail` any command at all. It is a pulled image, and the only operations are inspect, logs and restart.
- A mounted Docker socket is root on the host. Keep this layer's code small enough to be read in one sitting, and keep it that way.

## Outputs

`admin/src/docker/` (interface, real implementation, fake, list of known commands), helper scripts added to the images with their tests, evidence in `docs/evidence/E4-05/`, results for A3.
