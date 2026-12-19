# VectorCraft as a clapp

This repository is [VectorCraft](https://github.com/storytold/vectorcraft) (the `UPSTREAM` file names the release it is
based on), made into a Clatch app. Upstream's own docs and rules (`AGENTS.md`, `docs/`) still apply; this page is only what
the clapp adds.

## How it fits together

```text
person ─ clicks, keys ─▶ VectorCraft window ─┐
                                              ├─▶ the open documents ─ one undo history
agent ── vectorcraft <verb> ─▶ control channel ┘
Clatch ◀── control pipe: register, signals ── the window
```

- `vectorcraft app` is the window Clatch launches (`apps/vectorcraft/src/clatch.rs`). Any launch that opens a window goes
  through Clatch's bootstrap: started by Clatch it connects before any other thread runs; started any other way it asks
  Clatch to start it and ends (and says so, and fails, if Clatch can't), never opening the plain app. `CLATCH_STANDALONE=1`
  runs the window with no launcher for development, only in a build made with `--features standalone` (shipped packages are not), using `CLATCH_DATA_DIR` as its data folder when that is an absolute path.
  `--version` and `--help` only print and need no Clatch; DWG conversion runs in a child copy of the program.
- The launcher's shutdown request (and a dropped pipe) ends the window without a question: every unsaved document is
  first written to the recovery copies in the data folder, which the next start offers, and never over the person's own file.
  If the copies can't cover them all (no recovery folder, a write failed, a document too complex for Data Recovery, a
  script running), the window asks as its own Quit does. The person closing the window is always asked.
- It answers ping and keeps everything it writes in `CLATCH_DATA_DIR`.
- `vectorcraft <verb>` is the agent's CLI (`apps/vectorcraft-agent`, `vectorcraft help` is its manual). It finds the window's
  control channel by the connection file in the data folder and runs each verb on the window's own session, so the
  person's canvas shows the change at once and an undo takes it back.
- Under Clatch the window's control channel is the launcher's, on a free port with a token only the person's account can
  read. The start-up update check and VectorCraft's own agent-integration setup are off under Clatch.

## The verbs are the grants

Each is declared in `clapp/clatch.json` and is its own permission (`Bash(vectorcraft <verb>:*)`).

| look | draw and change | keep | everything else |
|---|---|---|---|
| `status` `objects` `look` | `new` `open` `draw` `text` `set` `transform` `align` `order` `group` `delete` `select` `undo` `redo` | `save` `export` | `commands` `do` |

`do <command> [key=value]...` runs any registered VectorCraft command (`commands [word]` lists them with their parameters), so
new releases' features (gradients, pathfinder, font tools, quick actions...) are reachable without a verb of their own.
It is the broad grant: it can save, export, print or close files like the person's menus can.

## Signals

| signal | type | carries |
|---|---|---|
| `view` | buffered | what the person looks at (replaced in place until the agent's next prompt) |
| `edited` | context | what the person changed |

Only the person's actions signal, never the agent's own.

## Building

`clapp/pack.ps1` (Windows) and `clapp/pack-macos.sh` (macOS, `aarch64-apple-darwin` or `x86_64-apple-darwin`) build the app and
the agent and pack `clapp/out/com.breksos.vectorcraft-<os>-<arch>.clapp`. `.github/workflows/clapp.yml` and `clapp-macos.yml`
run them. The package holds the two bare programs, not VectorCraft's own installers: no `.app` bundle, Finder extensions or
file-type registration.

## Tests

`cargo test -p vectorcraft-agent -p vectorcraft` includes tests that `vectorcraft help` and the dispatch match the verbs in
`clatch.json`, and that the signals the app sends match the ones it declares.

## Updating

`scripts/update-upstream.ps1 <version>` applies a newer upstream release as one commit (see `UPSTREAM`); `.github` is never
imported. Afterwards raise `version` in `clapp/clatch.json` and compare the release's new commands with the verbs.
