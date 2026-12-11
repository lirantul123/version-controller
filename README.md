# VC — REV Distributed Version Control System

VC is a modern, production-grade distributed version control system written in Rust,
inspired by Git but built as an independent implementation.

## Quick start

```bash
vc init
vc add .
vc commit -m "Initial commit"
vc log
vc status
```

## Core commands

| Command | Description |
|---------|-------------|
| `vc init` | Initialize a new VC repository |
| `vc add <path>` | Stage file(s) for commit |
| `vc commit -m <msg>` | Create a commit from staged changes |
| `vc log` | Show commit history |
| `vc status` | Show working tree status (color-coded) |
| `vc diff` | Show unstaged changes vs HEAD |
| `vc rm|remove|r <file>...` | Remove file(s) from working tree and index |
| `vc checkout <branch>` | Switch/create a branch and checkout files |
| `vc branch [-c\|-d] <name>` | List, create (-c), or delete (-d) a branch |
| `vc tag <name>` | Tag current commit |
| `vc merge <branch>` | Fast-forward merge a branch into HEAD |
| `vc fsck` | Verify object integrity |
| `vc show added` | List staged files |
| `vc show commited` | List files in HEAD commit |
| `vc show pushed` | List files last pushed |

## Remote

| Command | Description |
|---------|-------------|
| `vc remote add <name> <url>` | Add a remote repository |
| `vc remote list` | List configured remotes |
| `vc remote remove <name>` | Remove a remote |
| `vc fetch <remote>` | Fetch objects and refs from a remote |
| `vc push <remote> <branch>` | Push a branch to a remote (atomic) |
| `vc pull <remote> <branch>` | Fetch and fast-forward merge |
| `vc clone <url> [dir]` | Clone a remote repository |
| `vc serve [port]` | Start the VC HTTP remote server |

## Status colors

- Blue = staged (in index)
- Red = modified or deleted (tracked but changed/missing on disk)
- Orange = untracked (new file, not yet added)

## Roadmap

- Phase 4: TLS, authentication/authorization, concurrency locking, corrupted-repo recovery, 3-way merge
- Phase 5: User accounts, organizations, web interface, pull requests, CI/CD

Built in Rust with `tokio`, `reqwest`, `serde`, and `sha2`.
