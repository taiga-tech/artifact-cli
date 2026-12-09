# Development instructions

- Use the Rust version pinned in `mise.toml`.
- Run `mise run check` after changing executable code. Tests must use dummy
  credentials and local HTTP fixtures; never read a developer's real login.
- Preserve the read-only authentication contract: do not log in, refresh,
  persist, print, or modify Claude Code credentials.
- Keep control-plane requests fixed to `https://api.anthropic.com` and disable
  redirects. Never send the OAuth bearer token to artifact asset hosts.
- Preserve version preconditions for writes and reject conflicting updates.
- Keep `create --dry-run` and `push --dry-run` offline and free of local writes.
- Log identifiers and outcomes only: never credentials, headers, bodies, URL
  queries, asset URLs or error messages. Dry runs write no log. Tests that run
  the binary set `XDG_CONFIG_HOME` to a temporary directory.
- Treat pulled content and remote paths as untrusted data. Keep path, size,
  symlink, manifest completeness and digest checks.
- Keep deployment source collection limited to prebuilt static files. Do not
  execute package scripts implicitly. Use pnpm when a sample requires Node.js.
- Keep source files near 300 lines by separating responsibilities.
- Keep the layers `cli` → `commands` → `api` / `files` / `config` / `auth`.
  `log` depends only on `config` and holds the `tracing` setup; `commands` and
  `api` emit events with the `tracing` macros.
  Group modules by domain in directories, not by file name prefixes or
  suffixes; test file names inside `tests/` are exempt. Put tests in the
  domain's `tests.rs` or `tests/`, and shared test fixtures in
  `tests/fixtures`. Small unit tests may stay in the file they test.
  HTTP requests belong in `src/api/`.
- Do not add `mod.rs`: put a module in `name.rs` and its children in `name/`.
- Never add real credentials, copied credential stores, environment dumps,
  signed asset URLs, or production API recordings to fixtures or documentation.
- Preserve third-party license notices when adapting upstream behavior.
- Update command documentation when changing flags, JSON output or state files.
- Update `docs/api-matrix.md` when adding, changing or verifying an API route.
  Verify writes against the live service only on artifacts created for that
  check; never edit or delete existing artifacts.

# Agent operation

Use `artifact --json` when consuming command results programmatically.
Use `artifact doctor --online` only when the requested work needs server access.
Use `artifact pull ID --output NEW_DIRECTORY` before editing an existing remote
artifact. Run `artifact diff` and `artifact push --dry-run` before publishing
the user's authorized changes. Reuse the saved base version; do not suppress a
version conflict or silently replace it with the latest version. After
`outcome_unknown`, do not rerun the command; check history or use
`push --resend-attempt ATTEMPT_ID`. Never resend writes automatically.

`file replace` and `file patch` change single files without a local copy.
Their base version is the version that was read; never replace it with the
latest. They cannot be resent with `push --resend-attempt`.

An explicit user request to update an artifact authorizes the corresponding
push. Do not infer authorization to delete an artifact or broaden its sharing
from a request to edit local files.
