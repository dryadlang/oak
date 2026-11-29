# dryadup

`dryadup` installs Dryad and Oak and switches between their versions. It is the
program behind `curl -fsSL https://dryadlang.org/install.sh | sh`.

## Layout

Everything lives below one directory, `~/.dryad` (or `$DRYAD_HOME`):

```text
~/.dryad/
  bin/dryad  bin/oak  bin/dryadup    links to the versions in use (copies on Windows)
  versions/<tool>/<version>/         one directory per installed version
    bin/<tool>
    share/dryad/stdlib/…             Dryad only
  active/<tool>                      the version in use, as text
  env  env.fish                      scripts that put bin/ on PATH
  tmp/                               unpacking happens here
```

Only `bin/` is on `PATH`. Switching version is one atomic rename of a link, so a
shell never sees a half-switched installation. A version directory is unpacked
in `tmp/` and renamed into place, so it is either complete or absent. Dryad
finds its standard library at `<exe>/../share/dryad/stdlib`, which is why
versions can be moved and live side by side.

## Commands

| Command | Does |
|---------|------|
| `dryadup install [TOOL[@VERSION]…]` | Installs and switches to the tools (dryad and oak when none is named). `--pre` lets `latest` be a pre-release, `--no-activate` installs without switching |
| `dryadup use TOOL[@VERSION]` | Switches to an installed version (`latest` is the newest installed) |
| `dryadup list [TOOL] [--remote] [--pre]` | Lists installed versions (`*` marks the active one), or with `--remote` those that can be installed on this platform |
| `dryadup uninstall TOOL@VERSION [--force]` | Deletes a version. The active one needs `--force` |
| `dryadup update [TOOL…]` | Moves installed tools to their newest version |
| `dryadup which TOOL` | Prints the path of the version in use |
| `dryadup env [--shell bash\|zsh\|fish\|sh]` | Prints the commands that put `bin/` on `PATH` |
| `dryadup setup [--pre] [--no-modify-path] [--yes]` | First-time setup: adopts this program, installs dryad and oak, sets up `PATH` |
| `dryadup doctor` | Checks `PATH` and that every active version is there. Exits 1 on a problem |

A tool is `dryad`, `oak` or `dryadup`. `dryadup update` includes `dryadup`
itself.

## Releases

Each tool is installed from the GitHub releases of the repository that builds
it (`dryadlang/source` for dryad, `dryadlang/oak` for oak and dryadup). A
release carries one archive per platform, `<tool>-<version>-<target>.tar.gz`
(`.zip` on Windows), and one `SHA256SUMS`. Targets: `x86_64-linux`,
`aarch64-linux`, `x86_64-macos`, `aarch64-macos`, `x86_64-windows`,
`aarch64-windows`.

A tool is available where it has an archive: a release with no archive for the
platform does not exist as far as that machine is concerned, so `latest` is the
newest release **that can be installed here**.

Before anything is unpacked:

- the archive's SHA-256 must match `SHA256SUMS`; a release without checksums is
  refused;
- only regular files and directories are written, every path stays below the
  destination, and the total size is bounded; symbolic links and hard links are
  refused;
- downloads are https only.

## Not tied to GitHub

`DRYADUP_API` replaces the GitHub API base URL (default
`https://api.github.com`). A server that answers
`GET /repos/<owner>/<repo>/releases` like GitHub does, listing assets with a
`name` and a `browser_download_url`, can stand in for it. Plain `http://`
downloads are accepted only from a server that was itself reached over `http://`
(a local mirror).

## Shell setup

`dryadup setup` writes `<home>/env` and adds one line to the shell's profile
(`.bashrc` and `.profile` for bash, `.zshenv` for zsh, a `conf.d` file for fish),
between `# >>> dryadup >>>` and `# <<< dryadup <<<`. Running it again changes
nothing; `--no-modify-path` leaves profiles alone.
