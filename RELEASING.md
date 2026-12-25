# Release process for Nickel

You're ready to release a new version of Nickel - congrats!

This document explains how to do so step by step while keeping the various
crates and dependent repositories (such as the website) in a consistent state.

## Steps to make a release

### Releasing script

**IMPORTANT**: Since the 1.4 release, `scripts/release.sh` takes care of bumping
version numbers, updating local cross-dependencies, creating a clean release
branch, updating the stable branch and publishing to crates.io.

The covered steps are still described below for your information, but you
shouldn't need to actually perform them manually.

You'll still have to do the GitHub release, redeploy nickel-lang.org manually,
and backport changes to `master`, which are all described below as well.

#### Script requirements

- A relatively recent bash (>= 4.4)
- git
- tomlq
- jq (used to parse the output of `cargo metadata`)
- curl (used to query the crates.io index)
- cargo
- You will need to be signed in to `crates.io` with a GitHub
    account that is part of the [Nickel Core
    team](https://github.com/orgs/nickel-lang/teams/core), and have a
    `crates.io` API key saved locally on your machine (normally via `cargo
    login`). For help with this, contact the Nickel maintainers.

Once `master` is in a releasable state, start the script from the root of the
`nickel` git repository with an argument that is either `major`, `minor` or
`patch`, indicating how to bump the version number. For example:

```console
$ ./release.sh minor
++ Nickel release script
++
++ This script will:
[..]
```

### About the version numbers

The crates of the workspace fall into the following categories:

- The libraries that other members depend on with an explicit version in
  the `[workspace.dependencies]` of the root `Cargo.toml` (
  `nickel-lang-core`, `nickel-lang-flock`, etc.).

  Their version numbers take the form `0.W.U` and their public APIs are not
  considered stable. Since the pinned version is what ends up in the published
  manifests of the dependents, the script bumps those crates to `0.(W+1).0` on
  every release (with your consent), together with the pins referencing them.

- `nickel-lang`, the stable C ABI library. Its version follows its own scheme
  and is bumped by hand when the ABI changes. The script never bumps it, but it
  will be published if you manually change its version number.

- The crates that share the version number of the Nickel language itself via
  `version.workspace = true` (currently `nickel-lang-cli`, `nickel-lang-lsp` and
  `py-nickel`). Their version is bumped together at each release.

- The crates that are never published to crates.io, marked as `publish = false`
  in their manifest (`nickel-lang-utils`, `lsp-harness`, etc.).

  They are either internal helpers (tests, benchmarks, formatting) or external
  bindings (Python or WASM bindings). Dev dependencies helpers are specified as
  path dependencies of the workspace, and are automatically ignored by cargo
  during release.

  The version of `nickel-wasm-repl` isn't managed by the release script: bump
  it by hand if needed.

Note that the categories aren't mutually exclusive: `py-nickel` follows the
language version but isn't published as a Rust crate.

### Prepare

**IMPORTANT**: this section is covered by the `release.sh` script, and is only
kept for information purpose. Usually, you shouldn't have to perform the
following steps manually.

1. Branch out from `master` to a dedicated branch `X.Y.Z-release`:
   `git checkout -b X.Y.Z-release`
2. Bump the overall workspace version number in `Cargo.toml` to `X.Y.Z`. This
   will be automatically propagated to the CLI, the Nickel language server and
   py-nickel.
3. Update the current version number mentioned in `doc/manual/introduction.md`
   with the new one set in step 2. Grep for the previous version
   number in the various README files, as the latest version is sometimes
   mentioned, and update if needed.
4. Bump the version number of the crates pinned with an explicit version in
   `[workspace.dependencies]` (see [About the version
   numbers](#about-the-version-numbers)).

   Afterwards, adjust the version numbers of the dependencies of the published
   crates in `Cargo.toml` accordingly. The internal test helpers
   `nickel-lang-utils` and `lsp-harness` are path-only dependencies: they
   carry no version number and thus don't need any update.

   For example, in

   ```toml
      nickel-lang-core = { version = "0.1", path = "./core", default-features = false }
   ```

   adjust the version `0.1` to reflect the new version number.
5. Make sure that everything builds: run `nix flake check` at the root of the
   repository.
6. Add the changelog since the last release in RELEASES.md. GitHub is able to
   automatically generate release notes: refer to [this
   guide](https://docs.github.com/en/repositories/releasing-projects-on-github/automatically-generated-release-notes).
   While the output needs to be reworked, it's a useful starting point. Commit
   and push your changes.
7. Set the `stable` branch to point to your new `X.Y.Z-release`. Because the
   `stable` branch usually contains specific fixes, or cherry-picked commits,
   we'll have to force push. First save the previous state in a local branch:

   ```console
   git checkout stable
   git branch stable-local-save
   ```

   Update the `stable` branch:

   ```console
   git checkout stable
   git reset --hard X.Y.Z-release
   git push --force-with-lease
   ```

   If anything goes wrong, you can reset `stable` to its previous state:

   ```console
   git checkout stable
   git reset --hard stable-local-save
   git push --force-with-lease
   ```

### Release on crates.io

**IMPORTANT**: this section is covered by the `release.sh` script, and is only
kept for information purpose. Usually, you shouldn't have to perform the
following steps manually.

1. Pre-generate the Nickel parser from the LALRPOP grammar:

   ```console
   temp_target_dir=$(mktemp -d)
   cargo check -p nickel-lang-parser --target-dir="$temp_target_dir"
   cp "$temp_target_dir"/debug/build/nickel-lang-parser-*/out/grammar.rs parser/src/grammar.rs
   rm -rf "$temp_target_dir"
   ```

   Commit it temporarily to please cargo, but it will be dropped later. Do not
   push.

2. Check that the binary crates install correctly. When installing from
   crates.io, cargo regenerates a fresh `Cargo.lock` instead of using the
   workspace's one. To reproduce this early, temporarily delete `Cargo.lock` and
   install the binary crates locally (**WARNING**: this will override your local
   Nickel installations):

   ```console
   rm ./Cargo.lock
   cargo install --force --path ./cli
   cargo install --force --path ./lsp/nls
   git restore ./Cargo.lock
   ```

3. Check that a dry run of `cargo publish` succeeds for the whole workspace:

   ```console
   cargo publish --workspace --dry-run
   ```

4. Publish the desired crates at once with `cargo publish --workspace`, passing
   `--exclude <crate>` for each crate that isn't part of the release (whose
   version didn't change). Note that `--exclude` accepts a single crate, so the
   flag must be repeated for every excluded crate:

   ```console
   cargo publish --workspace --exclude <crate1> --exclude <crate2> [..]
   ```

   You will need to be signed in to `crates.io` with a GitHub account that is
   part of the [Nickel Core
   team](https://github.com/orgs/nickel-lang/teams/core), and have a `crates.io`
   API key saved locally on your machine (normally via `cargo login`). For help
   with this, contact the Nickel maintainers.

5. Drop the temporary commit of step 1:
   `git reset --hard HEAD~`

### Release on GitHub

1. Do the [release on
   GitHub](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository),
   Make sure that you set `X.Y.Z-release` as the target branch and have GitHub
   create the `X.Y.Z` tag on release.

2. Verify that the "Upload release artifacts" GitHub action is getting triggered
   and completes successfully, uploading a static Nickel binary and a Docker
   image for both x86-64 and arm64 Linux platforms.

### Redeploy nickel-lang.org with the new release

1. Checkout the [nickel-lang](https://github.com/tweag/nickel-lang.org/)
   repository.
2. Branch out from `master` and update the Nickel input:

   ```console
   git checkout -b release/X.Y.Z
   nix flake update nickel
   git add flake.lock
   git commit -m "Update to Nickel vX.Y.Z"
   git push -u origin @
   ```

   Open a pull request on the nickel-lang repository. Once the CI is green and
   the PR is merged, nickel-lang.org will be automatically redeployed with the
   new version of Nickel used for the playground and the documentation.

### Port changes to master

1. Cherry-pick the following commits into separate PRs to `master`:
     - Bumping the version numbers done in Preparation 2.
     - Updating release notes done in Preparation 6.
     - Fixes that you made locally for `nix flake check` or other commands.
2. Profit!
