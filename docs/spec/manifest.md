# oak.toml and package names

Version 1. A manifest is a TOML document with a `[package]` table and an
optional `[dependencies]` table. Unknown tables and fields are errors, so a
typo is never silently ignored.

## Package names

`name` or `@vendor/name`. Each segment:

- is 1 to 64 bytes;
- starts with a lowercase letter or digit;
- contains only `a-z`, `0-9`, `-` and `_`.

The install path of a package below `dryad_modules/` is its name as written
(`dryad_modules/@vendor/name/`).

## `[package]`

| Field | Required | Meaning |
|-------|----------|---------|
| `name` | yes | Package name |
| `version` | yes | A semantic version (`1.2.0`, `1.0.0-alpha.1`) |
| `type` | no | `"library"` (the default and the only accepted value) |
| `entry` | no | Main module: a relative path made of normal components, no `..` |
| `dryad` | no | Semver range of Dryad versions the package supports |
| `description` | no | One line |
| `license` | no | An SPDX expression |

## `[dependencies]`

Keys are package names. A package cannot depend on itself. A value is either a
table or a shorthand string.

### Tables

Exactly one source:

- `git = "<url>"`: an `https://` URL, an `ssh://` URL, or an scp-like
  `user@host:path`. A URL never starts with `-` or contains whitespace or
  control characters.
- `path = "<directory>"`: relative to the manifest, or absolute.

A git dependency takes **exactly one** selector:

| Selector | Meaning |
|----------|---------|
| `version = "^1.2"` | Highest tag `v<semver>` satisfying the range |
| `tag = "v1.0.0"` | One tag |
| `rev = "0123abc"` | One commit: 7 to 64 hex digits |
| `branch = "main"` | The head of a branch (not reproducible without the lockfile) |

Tags and branches are non-empty, do not start with `-`, do not contain `..`,
whitespace or control characters. A path dependency takes no selector.

### Shorthand

`host:owner/repo@range` is a git dependency with a `version` selector. Known
hosts: `github`, `gitlab` (`https://gitlab.com/`), `codeberg`
(`https://codeberg.org/`). For tags, branches and revisions use the table form.

## Errors

Every failure has a stable code. The conformance suite checks that a client
reports the same code for the same document.

| Code | Cause |
|------|-------|
| `syntax` | Invalid TOML, a missing or unknown field, or a value of the wrong type |
| `invalid-name` | `package.name` |
| `invalid-version` | `package.version` |
| `unsupported-type` | `package.type` is not `library` |
| `invalid-dryad-requirement` | `package.dryad` |
| `invalid-entry` | `package.entry` |
| `self-dependency` | The package lists itself |
| `invalid-dependency-name` | A key of `[dependencies]` |
| `invalid-dependency` | A value that is neither a string nor a valid table |
| `dependency-no-source` | Neither `git` nor `path` |
| `dependency-two-sources` | Both `git` and `path` |
| `dependency-no-selector` | A git dependency without a selector |
| `dependency-many-selectors` | More than one selector |
| `dependency-selector-on-path` | A selector on a path dependency |
| `dependency-bad-url` | Unsupported git URL |
| `dependency-bad-version` | A range that does not parse |
| `dependency-bad-reference` | A tag, branch or revision that is not acceptable |
| `dependency-bad-path` | An empty path or one containing NUL |
| `dependency-bad-shorthand` | Malformed shorthand |
| `dependency-unknown-host` | Unknown shorthand host |
