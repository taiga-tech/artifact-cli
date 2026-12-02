# Commands and limits

## New artifacts

Use `artifact --json create ./dist --title "Title" --dry-run`, then the same command without `--dry-run` when creation is authorized. A single HTML file is also supported. The CLI requires prebuilt static output; it does not install dependencies or build source projects. Use pnpm for a requested JavaScript build.

To create a typed artifact (slides, documents, design systems, sheets, whiteboards), run `artifact --json types` to choose a type, then `artifact --json create --type <type_id-or-name> --title "Title" --output <new-directory>`. The CLI creates it, enforces owner-only access and pulls it into the new directory. Follow the pulled `SKILL.md` to add the artifact's own files (such as under `project/`), then `push`. If `remote_created` is true but `ok` is false, do not create again; continue with the returned `artifact_id`.

The CLI writes `.artifact.toml` and `.artifact-state.json` beside a source HTML file or within a source directory. The files contain the target, relative source path, baseline version, and hashes, plus the type-owned paths of a typed artifact; no credentials.

Creation and owner-only permission enforcement are separate requests. Creation is not guaranteed to be private from the first instant. If the user requires atomic confidentiality, explain the limitation before publishing sensitive material rather than claiming a guarantee.

## Existing local project

```bash
artifact init <id-or-url> --source ./dist
artifact --json info
artifact --json push --base-version <verified-live-version> --dry-run
artifact --json push --base-version <verified-live-version>
```

Initialization is offline and does not establish a baseline. Inspect the live version before the first push. The source must remain within the configured project directory. Later pushes use the saved baseline.

## History and rollback

```bash
artifact --json history <target>
artifact --json rollback <target> --to-version <retained-version> --dry-run
artifact --json rollback <target> --to-version <retained-version>
```

Rollback dry-run reads the service but does not write it. Rollback deploys the old original files as a new version and preserves sharing. Local source and state remain unchanged; pull into a new directory before continuing from the restored baseline.

## Sharing and deletion

```bash
artifact --json share <target>
artifact --json share <target> --mode private --yes
artifact --json share <target> --mode org --yes
artifact --json delete <target> --yes
```

`private` selects owner-only access and clears explicit readers. `org` allows organization access while retaining existing explicit readers. Only perform these changes when authorized. Deletion requires an explicit target and retains local files.

## Watch

`artifact --json watch --once` checks a synchronized project and publishes a stable change once. Without `--once`, the process keeps watching until stopped. Defaults are a 2,000 ms poll and 750 ms debounce. Conflicts, credential failures, unstable files during preparation, or metadata failures stop the process. Do not start a persistent watcher unless requested.

## Output

Normal output is formatted JSON. `--json` emits one compact object to stdout, including errors. Continuous watch emits JSON Lines. `open --json` prints a URL without opening a browser.

Exit codes: `0` success, `1` remote/filesystem/partial failure, `2` invalid input/configuration (including `type_file_locked`, `capability_not_declared`, `summon_already_answered`), `3` authentication required, `4` version conflict, `5` outcome unknown (`outcome_unknown`, carries `attempt_id`), `6` refused for now or plan limit (`publish_settling`, `rate_limited`, `service_unavailable`, `plan_limit`).

## Static asset boundaries

- New directory exports only; existing directories are not overwritten.
- One direct deploy carries at most 256 files and 16 MiB of encoded JSON; larger content is staged first (one file up to 18 MiB, `route` in `--dry-run`); a typed artifact's type files are not uploaded and do not count. Pulled copies and local collection allow up to 4080 files and 256 MiB.
- `index.html` is required. Binary upload content uses Base64.
- Hidden paths, `node_modules`, and `target` are skipped on collection. Symlinks, unsafe paths, unsupported upload types, and invalid UTF-8 text are rejected.
- Directory pushes replace the complete deployed file set. Removed local files disappear from the next version.
- Typed artifacts (slides, documents, design systems) mix type-owned files (`index.html`, `SKILL.md`, `artifact-type/`) with the artifact's own files (such as `project/`). `pull` records the type files in `.artifact-state.json`; `push` and `rollback` leave them out (`type_files_excluded`). Edit only the artifact's own files; a changed type file stops the push before upload.
- `diff` reports added/modified/deleted paths and hashes, not a line-by-line diff. `diff --remote` performs a service read.
- Artifacts from every surface are in scope. Reads (`list`, `info`, `history`) are verified for Code, chat, Cowork and Design artifacts; artifacts shared by others may return HTTP 403 for `info`. Runtime databases and backend services are outside this CLI's scope.
