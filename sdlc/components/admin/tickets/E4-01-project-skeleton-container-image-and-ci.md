# E4-01: Project skeleton, container image and CI for the Rust service

**Epic:** E4 (Admin service and interface)
**Layer:** Foundation
**Size:** M
**Depends on:** Epic 3 closed (tag `e3-complete`) and `epic-4-admin/INPUTS.md` present
**Hypotheses covered:** none directly (foundation for all)

## Context

Everything in this epic is code, so before any feature exists the project needs a place to live, a way to be built into a container image, and a pipeline that refuses bad code from the first commit. Getting this right early is cheap. Getting it wrong means every later ticket fights the tooling.

This ticket creates an **empty but complete** service: it starts, logs, answers a health request, shuts down cleanly, builds into an image, is added to the Compose files, and is built, linted, tested and published by the same pipeline as the other images.

## What to do

1. Create the Rust project in `admin/` with the module layout from section 5 of `EPIC.md` (`state`, `render`, `secrets`, `docker`, `apply`, `web`, `status`), each module containing only a short comment saying what it will hold. Commit the lock file. Pin the toolchain version (record it in `docs/FINDINGS-E4.md`).
2. Add the dependencies that this ticket needs, using the crates already named in `technical.md` section 4.2 for the web server, the runtime, logging and errors. For **every** dependency, write one line in `admin/DEPENDENCIES.md`: what it is for, why it is not avoided, and its license. Dependencies for later tickets are added by those tickets, each with its line.
3. Write `main.rs` so that it:
   - reads its configuration **only from environment variables**, with documented names and defaults: the data folder for state files (`/data/config`), the keys folder, the listen address (`0.0.0.0:8080` inside the container), the Compose project name, the name of the internal mailbox domain `L` (set at install time, PRD IR and `technical.md` 4.3), the log level, and the path of the Docker socket;
   - refuses to start, with a clear message and a non-zero exit code, if a required value is missing or invalid;
   - starts the logging system, writing to **standard output** in a plain, readable line format, with a rule that no code may log a password, a hash, a key or a request body;
   - starts the web server with one unauthenticated route, `/healthz`, which returns only the word `ok` and a success status (no version, no details);
   - **shuts down cleanly** on the stop signal Docker sends: stops accepting requests, lets running requests finish, and exits with code 0. (How an **in-progress apply** behaves on this signal is decided in E4-09. For now, document the question with a comment.)
4. Write `admin/Dockerfile` as a **multi-stage build**: a build stage that compiles with the locked dependencies only, and a small final stage containing the binary, the templates and the static files, and nothing else (no compiler, no source). Pin both base images by tag (the build image and the final image use the Debian release recorded in Epic 1 where practical). Record the final image size.
5. Run the service as a **non-root user** in the image. The Docker socket on the host has its own group number, which varies between hosts. Decide, test and record how the container gets access to it (an additional group given in the Compose file, with the group number as a variable) and record plainly in the Dockerfile and in `FINDINGS-E4.md` that, because the socket is effectively root on the host, running as non-root is **defense in depth only**, not a security boundary.
6. Add `admin` to `compose.yaml` and `compose.release.yaml`:
   - the Docker socket mounted into this service **and no other**;
   - the config volume mounted read-write here (the other containers keep it read-only);
   - the keys volume (`dkim-keys`, as decided in Epic 2) read-write here;
   - the port published only on an **internal interface**, controlled by a variable with a safe default of `127.0.0.1:8080` (the installer sets the real internal address in Epic 5; never `0.0.0.0` by default);
   - a stop grace period long enough for a clean shutdown (record the value and why);
   - a health check using the health route;
   - `admin` starts **first** among the services and the others wait for it to be healthy (the startup order from `technical.md` section 6).
7. Extend the pipeline (`.github/workflows/images.yml`):
   - a **fast stage** that runs, for the Rust code: the formatting check, the linter with warnings treated as errors, and the unit tests;
   - a dependency check for known vulnerabilities and license problems (use the tools you find appropriate and record the choice; the stage fails on a known vulnerability, with a documented way to accept one temporarily);
   - `admin` added to the image build matrix (a one-line change by design, from E1-13), so it is built, tested with the rest, and published on pushes to `main` with the commit-hash tag and `latest`, and the standard labels;
   - build caching so the Rust build does not take the whole pipeline's time. Record the build time with and without the cache.
8. Write a short `admin/README.md`: how to build, run, test and lint locally, the environment variables, and where each module will live.

## Acceptance criteria

- `docker compose up -d --build admin` builds the image and the container becomes healthy. `docker compose logs admin` shows start-up lines with no secrets.
- The service **refuses to start** with a clear message when a required variable is missing or invalid. Test each required variable.
- `docker compose stop admin` ends with exit code 0 within the grace period.
- The final image contains only the binary, templates, static files and what it needs to run. Show the file list. The size is recorded.
- The Docker socket is mounted into `admin` and into no other service (check with `docker compose config`).
- The published port defaults to the local interface only.
- A push with a formatting error, a warning, or a failing test **fails** the fast stage, and nothing is published. Demonstrate with a throwaway branch.
- `admin` appears in the build matrix and a push to `main` publishes it with the right tags and labels.
- `admin/DEPENDENCIES.md` lists every dependency with its purpose and license.

## How to test

```
docker compose up -d --build admin
docker compose ps                                    # healthy
curl -s http://127.0.0.1:8080/healthz                # "ok"
docker compose logs admin | head -20
docker compose exec admin id                         # non-root user and the extra group
docker compose exec admin ls /                       # nothing unexpected
docker image ls --format '{{.Repository}} {{.Size}}' | grep admin

# Missing variable
docker compose run --rm -e COMPOSE_PROJECT= admin   # must fail with a clear message, non-zero exit

# Clean stop
time docker compose stop admin; docker compose ps -a admin     # exit code 0

# Pipeline
git checkout -b break-fmt && printf 'fn  x( ){ }\n' >> admin/src/main.rs && git commit -am "break" && git push
gh run list --workflow images.yml --limit 3          # fast stage failed, no image published
```

## Notes and pitfalls

- The socket's group number differs between machines. A hard-coded number works in the lab and fails at the client. Make it a variable and document how the installer finds it.
- Do not add a dependency "because it might be useful". Every dependency is a supply-chain decision, and the line in `DEPENDENCIES.md` is the review.
- A build that downloads dependencies at image build time without the lock file gives different images on different days. Always build with the locked dependencies.
- The health route must reveal nothing. It is reachable without logging in.

## Outputs

`admin/` skeleton, `Dockerfile`, `DEPENDENCIES.md`, `README.md`, Compose changes, the extended workflow, image size and build times in `docs/FINDINGS-E4.md`.
