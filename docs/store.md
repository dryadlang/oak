# The store

Fetched packages live in one cache shared by every project, addressed by the
[canonical tree hash](spec/tree-hash.md) of their files.

```text
~/.oak/                         (OAK_HOME overrides the location)
  store/sha256/<64 hex digits>/ one package tree per hash, read-only
  tmp/                          where trees are built before they are moved in
```

## Properties

- **Content-addressed.** An entry's name is the hash of its files, so it never
  goes stale, identical content from different repositories is stored once, and
  any entry can be checked at any time (`Store::verify` re-hashes it).
- **Atomic.** A package is fetched into `tmp/`, hashed, and then renamed into
  place. A reader never sees a half-written entry, and two processes adding the
  same package both succeed.
- **Checked against the lockfile.** With an expected hash, a fetch that produces
  different files stores nothing and reports a checksum mismatch. If the entry
  already exists nothing is fetched at all.
- **Read-only.** Entries have no write permission, so a package cannot be
  changed by accident. `Store::remove` restores the permission before deleting.

## Operations

| Call | Does |
|------|------|
| `Store::open(root)` / `open_default()` | Opens the store, creating its directories |
| `fetch(source, pin, expected)` | Ensures the package is stored and returns its hash |
| `contains(hash)` / `entry_path(hash)` | Whether an entry exists, and where it is |
| `verify(hash)` | Re-hashes the entry; errors if it is missing or corrupt |
| `list()` | Every hash in the store |
| `remove(hash)` | Deletes an entry |

Path dependencies are not stored: their files change, so they are linked from
where they are.
