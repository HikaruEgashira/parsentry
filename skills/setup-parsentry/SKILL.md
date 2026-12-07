---
name: setup-parsentry
description: >
  Install parsentry on this machine and keep it running: the CLI, the TLA+
  model checker, the local screen under launchd, automated discovery, and the
  scanning skill for the agent. Use when the user asks to install, set up or
  update parsentry.
compatibility: macOS (launchd) or Linux; needs git, Java 11+, Bun, sandbox-runtime (srt), and Claude Code or Codex CLI.
metadata:
  author: HikaruEgashira
  version: "4.0"
---

# Set up parsentry

Goal: `parsentry` runs locally with this machine's agent harness, its screen is up at
http://127.0.0.1:8766, discovery has drafted the first scan candidates, and the agent has the
scanning skill. Do every step yourself; stop only for something that needs the user's hands
(a password prompt, a login).

1. **Checkout.** `ghq get HikaruEgashira/parsentry` (or `git clone https://github.com/HikaruEgashira/parsentry`)
   and work from that directory. On an existing checkout, `git pull`.
2. **Prerequisites.** Check `git`, `java -version` (11 or later), `bun --version`, and at least one
   harness: `claude --version` or `codex --version`. Install what is missing with the machine's package
   manager (Homebrew, nix, apt). `cargo` is needed unless you use a release binary. `cue` (optional)
   validates Gemara catalogs and the EvaluationLog; without it they are not validated.
3. **CLI.** `cargo install --locked --path worker`, or download the release archive for this platform
   from https://github.com/HikaruEgashira/parsentry/releases and put `parsentry` on PATH.
   Confirm with `parsentry --version` (4.x).
4. **Model checker.** `parsentry setup` downloads the pinned `tla2tools.jar` and verifies its SHA-256.
5. **Sandbox.** Every agent run executes inside sandbox-runtime, and scans refuse to start agents
   without it. Install `srt`: `npm install -g @anthropic-ai/sandbox-runtime`, or with nix
   `nix build --out-link "$PARSENTRY_HOME/sandbox-runtime" nixpkgs#sandbox-runtime` and put its `bin`
   on PATH. On Linux also install `bubblewrap`, `socat` and `ripgrep` (on Ubuntu 24.04 allow
   unprivileged user namespaces: `sysctl kernel.apparmor_restrict_unprivileged_userns=0`). Check it:
   `srt -- sh -c 'echo ok'` prints `ok`, and `parsentry harness` shows `sandbox: srt <version>`.
   `scripts/install-launchd.sh` installs and checks it on macOS.
6. **Harness.** `parsentry harness` must list at least one profile. Without `$PARSENTRY_HOME/harness.yaml`
   (the path is printed) the `claude` / `codex` on PATH are used. To set the order, write profiles with
   `agent: claude | codex` and no `command`: parsentry adds the flags srt needs (Claude runs in its default
   auto mode and loads none of the user's settings). Do not write permission or sandbox flags yourself.
   When the harness signs in through a secret wrapper (e.g. `fdev secrets exec NAME --`), put it in
   `env_exec:`: it runs outside srt, and only the variables it sets reach the agent. A wrapper that
   prompts on a tty cannot run under launchd; make it non-interactive first (for gpg: pinentry-mac,
   not `pinentry-mode loopback`). Set `language: ja` when the user works in Japanese.
   ```yaml
   language: ja
   profiles:
     - name: claude
       agent: claude
       env_exec: fdev secrets exec claude-code --   # optional
       priority: 0
   ```
   Behind a TLS-inspecting proxy, export `NODE_EXTRA_CA_CERTS` (or `SSL_CERT_FILE`) before step 7 so
   launchd and the agents get it.
7. **Keep it running.** On macOS run `scripts/install-launchd.sh`: it loads `dev.parsentry.web`
   (the screen, restarted on exit and at login) and `dev.parsentry.discover` (discovery every 6 hours).
   On Linux, run `bun web/src/server.ts` under a systemd user unit with the same environment.
   Confirm `curl -s http://127.0.0.1:8766/api/health` returns `{"ok":true}`.
8. **Discovery.** Run `parsentry scope init` to write `$PARSENTRY_HOME/scopes.yaml` (defaults: `ghq root`
   and the user's GitHub user and organisations) and add what the user names (paths, `owner/repo`,
   organisations, URLs, hosts, keywords). `mcp: all` (in the default file) enumerates assets through the
   connected MCP servers, read-only. `parsentry discover` explores the scopes passively and records
   candidates and assets; the launchd job re-runs it when the file changes and on its interval. Confirm the
   Discovery page lists the scopes and candidates.
9. **Scanning skill.** `npx skills add HikaruEgashira/parsentry` so the agent can run scans on request.

Report: the version, the srt version, the harness profiles, the screen URL, and the top three discovery candidates
with their signals. The user starts scans from the screen.
