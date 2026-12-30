# artifact-cli

English | [日本語](README.ja.md)

[![CI](https://github.com/taiga-tech/artifact-cli/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/taiga-tech/artifact-cli/actions/workflows/ci.yml)
[![GitHub release](https://img.shields.io/github/v/release/taiga-tech/artifact-cli)](https://github.com/taiga-tech/artifact-cli/releases/latest)
[![crates.io](https://img.shields.io/crates/v/artifact-cli)](https://crates.io/crates/artifact-cli)
[![npm](https://img.shields.io/npm/v/@taiga-tech/artifact-cli)](https://www.npmjs.com/package/@taiga-tech/artifact-cli)
[![License: MIT](https://img.shields.io/github/license/taiga-tech/artifact-cli)](LICENSE)

A command-line tool that pulls, edits, and publishes Claude Artifacts from a terminal, using the login Claude Code has already saved. People and coding agents such as Codex and Claude Code run the same `artifact` commands.

> [!WARNING]
> This is an unofficial tool, not affiliated with or supported by Anthropic. It reads the credentials Claude Code stores on your machine and calls undocumented, private APIs, which can change and break the CLI without notice. Use it only with your own account, at your own risk, and check the service's terms.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/architecture-dark.svg">
  <img alt="You or an AI agent run artifact. It syncs a local project, reads Claude Code credentials read-only, calls api.anthropic.com with the OAuth token, and downloads files from the artifact file host with an asset token only." src="docs/images/architecture-light.svg" width="100%">
</picture>

## Demo

[`examples/hello/`](examples/hello/) is a two-file static page. `artifact create ./examples/hello --title "Hello"` publishes it as a new artifact at `https://claude.ai/artifact/<UUID>`. This is the page, rendered locally in Chromium:

<img alt="The examples/hello page: a white card with a heading and two paragraphs in Japanese on a light green background." src="docs/images/example-hello.png" width="720">

## When to use it

Use `artifact` to keep a Claude Artifact in a local folder or Git repository, edit it with your own editor or an agent, and publish the changes. It works on every artifact your account can see, whichever surface made it (Claude Code, chat, Cowork, or Design). Each publish checks the version first, so it stops instead of overwriting someone else's update.

It does not fit when you need:

- A login flow. The CLI never logs in; sign in with `claude auth login` first.
- Server-side code. It publishes static files only.
- The original source of a built page. `pull` downloads the files the artifact serves, not a React or Astro project.
- Shared artifacts that contain content written outside your organization. The service returns those only to Claude Code.

## Features

| Area          | Commands                                                            | What you get                                                      |
| ------------- | ------------------------------------------------------------------- | ----------------------------------------------------------------- |
| Sync a folder | `pull`, `push`, `status`, `diff`, `watch`, `init`                   | Publish local edits; stops on a conflicting update                |
| Create        | `create`, `create --type`, `types`                                  | New artifacts from HTML, a static build, or a type such as slides |
| Edit one file | `file list`, `file get`, `file replace`, `file patch`               | Changes without a local copy                                      |
| Versions      | `history`, `rollback`                                               | Restore earlier files as a new version at the same URL            |
| Manage        | `list`, `info`, `rename`, `pin`, `unpin`, `share`, `open`, `delete` | Sharing changes and deletion require `--yes`                      |
| Page data     | `db`, `assets`, `comments`, `profiles`, `contract`                  | The database, uploaded files, and comments a page uses            |

Run `artifact <command> --help` for every option, or read [docs/commands.md](docs/commands.md) (Japanese).

## Installation

`artifact` runs on macOS (Apple silicon and Intel), Linux (x64 and arm64), and Windows (x64).

Shell installer (macOS, Linux):

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/taiga-tech/artifact-cli/releases/latest/download/artifact-cli-installer.sh | sh
```

Homebrew (macOS, Linux):

```bash
brew tap taiga-tech/tap
brew install taiga-tech/tap/artifact-cli
```

npm:

```bash
npm install -g @taiga-tech/artifact-cli
```

pnpm:

```bash
pnpm add -g @taiga-tech/artifact-cli
```

mise:

```bash
mise use -g github:taiga-tech/artifact-cli
```

cargo-binstall (downloads the prebuilt archive from GitHub Releases):

```bash
cargo binstall artifact-cli
```

Cargo (builds from source; needs Rust 1.100 or later):

```bash
cargo install --locked artifact-cli
```

PowerShell installer (Windows):

```powershell
Invoke-WebRequest -Uri https://github.com/taiga-tech/artifact-cli/releases/latest/download/artifact-cli-installer.ps1 -OutFile artifact-cli-installer.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\artifact-cli-installer.ps1
```

Open a new terminal and check the install:

```console
$ artifact --version
artifact 0.1.1
```

The npm package needs Node.js 14.18 or later. Archives for manual installation are on [GitHub Releases](https://github.com/taiga-tech/artifact-cli/releases).

To update a release after v0.1.0 that you installed with the shell or PowerShell installer, run `artifact update` (v0.1.0 does not include it). With Homebrew, npm, pnpm, mise or Cargo, use that tool's update command. To uninstall, see [Update and uninstall](docs/commands.md#更新とアンインストール) (Japanese).

## Quick start

Prerequisites: [Claude Code](https://code.claude.com/docs/en/overview) installed on the same machine.

1. Sign in with Claude Code, then check that `artifact` can use the login.

   ```bash
   claude auth login
   artifact doctor --online
   ```

2. Make a page and dry-run it. A dry run checks the files without sending anything.

   ```console
   $ mkdir hello
   $ printf '<!doctype html>\n<title>Hello</title>\n<h1>Hello from artifact-cli</h1>\n' > hello/index.html
   $ artifact create ./hello --title "Hello" --dry-run
   {
     "artifact_id": null,
     "base_version": null,
     "dry_run": true,
     "encoded_bytes": 188,
     "files": 1,
     "ok": true,
     "operation": "create",
     "paths": [
       "index.html"
     ],
     "raw_bytes": 70,
     "remote_written": false,
     "route": "direct",
     "sha256": {
       "index.html": "9816a1584b9d80d35dace9111594d0e7037d9c14e83ca63690670bce979a3948"
     }
   }
   ```

3. Create the artifact. The CLI then sets its sharing to owner-only.

   ```bash
   artifact create ./hello --title "Hello"
   ```

4. Edit `hello/index.html`, review, and publish.

   ```bash
   cd hello
   artifact diff
   artifact push
   artifact open
   ```

## Usage

### Edit an existing artifact

Use an ID or URL from `artifact list` or the browser address bar.

```bash
artifact list
artifact pull 'https://claude.ai/artifact/<ID>' --output ./dashboard
cd dashboard
# edit the files
artifact diff
artifact push
```

`pull` writes into a new directory. `push` replaces the artifact's whole file set, so a file you delete locally is removed from the next version. If someone else published after your `pull`, `push` stops; pull into a new directory and apply your change again.

### Publish a build directory

`artifact` does not run builds. Build first, then link the output directory once. The first push needs the current version shown by `info`.

```bash
pnpm run build
artifact init 'https://claude.ai/artifact/<ID>' --source ./dist
artifact info
artifact push --base-version '<version from info>'
```

After that, `artifact push` is enough. `artifact watch` publishes automatically whenever the files change.

### What you can publish

- A single `.html` file, or a directory with `index.html` at its root.
- HTML, CSS, JavaScript, TypeScript declarations (`.d.ts`), JSON, text, Markdown, CSV, XML, SVG, images, fonts, WebAssembly, audio, video, and PDF files.
- Dot files, `node_modules`, and `target` are skipped. Symbolic links and other file types are rejected.

Size limits are in [docs/protocol.md](docs/protocol.md) (Japanese).

## Configuration

`artifact` reads the token Claude Code saved and never copies, prints, or refreshes it. When the token expires, run `claude auth login` again.

| Environment | Where the CLI reads                                                           |
| ----------- | ----------------------------------------------------------------------------- |
| macOS       | The `Claude Code-credentials` Keychain item, or `~/.claude/.credentials.json` |
| Linux, WSL  | `~/.claude/.credentials.json`                                                 |
| Windows     | `%USERPROFILE%\.claude\.credentials.json`                                     |

To use another Claude Code configuration directory, set `CLAUDE_CONFIG_DIR` or pass `--claude-config-dir`. Set `ARTIFACT_LOG=off` to stop the log in `~/.config/artifact-cli/logs/`.

`create`, `pull`, and `init` save `.artifact.toml` (artifact ID, source path, title) in the project. `create` and `pull` also save `.artifact-state.json`, which records the synced version; keep it out of Git. Neither file holds credentials.

## AI agent integration

The repository ships an agent skill, `manage-claude-artifacts`, that tells Codex, Claude Code, and other agents how to run `artifact` safely. Install it with the [skills CLI](https://github.com/vercel-labs/skills); install the `artifact` binary separately.

```bash
pnpm dlx skills add taiga-tech/artifact-cli --skill manage-claude-artifacts
```

Without the skill, an agent can follow the same rules:

- Pass `--json` and read both the JSON and the exit code.
- Run `artifact diff` and `artifact push --dry-run` before `artifact push`.
- On exit code 4 (version conflict), nothing was written. Pull again.
- On exit code 5 (outcome unknown), the write may have landed. Do not rerun the command; check `artifact history` first.

All exit codes are listed in [docs/commands.md](docs/commands.md#終了コードとエラーコード) (Japanese).

## Contributing

Development uses [mise](https://mise.jdx.dev/). Tests use dummy credentials, so no Claude account is needed.

```bash
git clone https://github.com/taiga-tech/artifact-cli.git
cd artifact-cli
mise trust
mise install
mise run check     # formatting, lints, and tests
mise run install   # install the local build
```

Read [AGENTS.md](AGENTS.md) for the project rules before opening a pull request. Release and verification steps are in [docs/releasing.md](docs/releasing.md) (Japanese).

## License

[MIT](LICENSE). Notices for linked dependencies are in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).
