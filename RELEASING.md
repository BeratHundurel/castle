# Releasing Castle

Castle releases are built by GitHub Actions for Windows x86-64 and ARM64 and for Linux x86-64. Each release contains standalone Castle and Castle MCP executables, an MSI installer for Windows, and SHA-256 checksums.

## Publish a release

1. Update `version` under `[workspace.package]` in `Cargo.toml`.
2. Refresh the lockfile:

   ```sh
   cargo update --workspace
   ```

   A local release build is unnecessary: the `Build` workflow already builds and packages every platform on each push to `master`. Check that its latest run passed.

3. Commit the version change:

   ```sh
   git add Cargo.toml Cargo.lock
   git commit -m "chore: release vX.Y.Z"
   ```

4. Tag that commit and push the commit and tag:

   ```sh
   git tag vX.Y.Z
   git push origin HEAD
   git push origin vX.Y.Z
   ```

The `Release` workflow checks that the tag matches the Cargo version, runs the same `Build` workflow for the tag, and creates the GitHub release with generated release notes.

To rerun publishing for an existing tag, open **Actions → Release → Run workflow** and enter the tag. Existing assets with the same names are replaced. For tags up to v0.6.1, also select the tag under **Use workflow from**, because the current workflow expects the newer source layout.

## Build caches

GitHub lets a tag restore caches saved on `master`, but not caches saved by another tag. Pushes to `master` therefore fill the dependency caches and releases only read them. A release compiles its dependencies from scratch when they or the Rust toolchain changed since the last `master` build, or when the caches were unused for seven days.

After changing a profile in `Cargo.toml`, bump `CACHE_PREFIX` in `.github/workflows/build.yml`; the cache key does not cover profiles.

## Version requirements

Release tags must use `vMAJOR.MINOR.PATCH`, for example `v0.2.0`. The tag without its leading `v` must exactly match the workspace version in `Cargo.toml`.

## Signing

Artifacts are currently unsigned. Before distributing Castle broadly, add Authenticode signing for both the executable and MSI in the release workflow to avoid Windows SmartScreen warnings.
