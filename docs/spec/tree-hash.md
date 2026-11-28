# Canonical tree hash

Version 1. One SHA-256 that identifies the files of a package, the same on every
machine. The lockfile stores it as the `checksum` of every git package, and Oak
verifies it on every install.

## What is hashed

- **Regular files only.** Directories are implied by file paths. Empty
  directories do not count.
- **Symbolic links, sockets, devices and other special files are errors.** A
  link could point outside the package.
- **File names must be valid UTF-8.**
- **A `.git` entry directly in the package root is ignored** (a checkout carries
  one). `.git` anywhere deeper counts like any other name.
- The owner-execute bit of each file counts. Other permission bits and
  timestamps do not.

## Paths

Relative to the package root, `/` separators, non-empty, with no empty, `.` or
`..` segment, no `\` and no NUL. Duplicates are an error.

## Algorithm

1. For each file, compute `digest = SHA-256(content)`.
2. Order the files by the bytes of their path.
3. The hash is the SHA-256 of:

   ```text
   "oak-tree-v1" 0x00
   for each file:
     u64 big-endian: length of the path in bytes
     the path bytes
     one byte: 0x01 if executable, otherwise 0x00
     the 32-byte digest
   ```

4. Write it as `sha256:` followed by 64 lowercase hex digits.

Lengths come before the data so field boundaries cannot be confused (`ab` + `c`
and `a` + `bc` hash differently). Hashing the content first lets an
implementation stream files.

## Conformance

[`spec/conformance/tree-hash/vectors.toml`](../../spec/conformance/tree-hash/vectors.toml)
lists trees with their expected hashes. The values were computed by an
independent Python implementation of the steps above.
