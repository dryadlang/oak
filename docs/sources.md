# Sources

A source turns a pinned revision into a directory of files. The `oak-source`
crate has two: git repositories and local directories. A new kind of source (a
registry, an archive) implements the `Source` trait; nothing else changes.

## Git

Oak runs the system `git`. Rules for every command:

- **Validated input.** The URL, tags, branches and revisions follow the manifest
  rules (see [spec/manifest.md](spec/manifest.md)) and come after `--`, so none
  can act as an option. Abbreviated revisions are expanded by fetching.
- **Only `https` and `ssh`.** `GIT_ALLOW_PROTOCOL` excludes `file`, `git` and
  `ext`.
- **Never interactive.** `GIT_TERMINAL_PROMPT=0` and ssh `BatchMode`: a missing
  credential is an error, not a prompt.
- **Stalls abort.** Under 1 kB/s for 30 s.
- **Nothing from the package runs.** Hooks are not part of a fetch, submodules
  are not fetched, and the result has no `.git`.

What it offers:

| Call | Gives |
|------|-------|
| `tags()` | Tags named `v<semver>`, newest first; annotated tags report their commit |
| `select(selector)` | A version range gives every matching tag, newest first (pre-releases only when the range asks for them); a tag, branch or revision gives one pin |
| `fetch(pin, dest)` | The files at that exact commit in an empty directory |

Fetching tries a shallow fetch of the commit and falls back to a full fetch for
servers that do not allow it.

## Local directories

`PathSource` copies a directory under the same tree rules as hashing: symbolic
links and special files are errors, a `.git` in the root is skipped, the
executable bit is kept.
