#!/usr/bin/env bash

# Nickel release script
#
# This script automates part of the process of releasing a new version of
# Nickel.
#
# For requirements, see RELEASING.md.
#
# [^tomlq-sed]: tomlq has an --in-place option that would make the update much
# more pleasant. Unfortunately, tomlq works by transcoding to
# JSON, passing the JSON to jq, and then transcoding back to
# TOML, which has the very unpleasant effect of removing all
# comments and changing entirely the formatting and the layout
# of the file. Thus, we resort to good old and ugly sed.
# This is of course less robust. For now, it seems largely sufficient, but it
# might break in the future if the Cargo.toml files style change.

# In some cases it can be useful to leave the workspace in the state it was to
# finish the release manually. In that case, set this variable to false.
DO_CLEANUP=true
# Where to branch off the release. It's `master` most of the time, but for patch
# releases it's common to not release current master but just cherry pick a few
# commits on top of the previous release.
#
# Ideally that would be specified as an argument. For the time being, having a
# variable makes it at least a bit more flexible than hardcoding master.
RELEASE_BASE_BRANCH="master"

# Perform clean up actions upon unexpected exit.
cleanup() {
  set +e

  if [[ $DO_CLEANUP == true ]]; then
    echo "++ Unexpected exit. Cleaning up..."

    for ((i=${#cleanup_actions[@]}-1; i>=0; i--)); do
      echo "++ Running cleanup action: ${cleanup_actions[$i]}"
      ${cleanup_actions[$i]} || true
    done
  else
    echo "++ Unexpected exit. Leaving the workspace in its current state (DO_CLEANUP=$DO_CLEANUP)."
  fi

  cleanup_actions=()
  exit 1
}

# Take a subdirectory containing a crate of the current workspace as the first
# argument and a variable name as the second argument. Read the crate version
# from Cargo.toml and populate the variable with an array of the three version
# numbers (major, minor, patch).
read_crate_version() {
  local -n version_array=$2 # use nameref for indirection: this will populate the variable named by the first argument
  local version
  version=$(tomlq -r .package.version "$1/Cargo.toml")
  # Shellcheck isn't able to understand that we're populating the caller's
  # provided variable `version_array` via namerefs and claims it's unused.
  # shellcheck disable=SC2034
  readarray -td'.' version_array <<< "$version"
}

# Take a string message as an argument and ask the user to confirm that the
# script should proceed with the next actions.
# If the user doesn't confirm, exit the script.
confirm_proceed() {
  read -p "$1. Proceed (y/n)?" -n 1 -r
  echo ""

  if [[ $REPLY =~ ^[Nn]$ ]]; then
    echo "++ Aborting..."
    cleanup
  fi
}

# Take a bash array representing a version (major, minor, patch) or (minor,
# patch) as an argument and print the corresponding version string
# ("major.minor.patch") This function uses nameref, so the argument must be a
# variable name and not a value.
#
# For example:
# ```
#   local version=(1 2 3)
#   print_version_array version
# ```
print_version_array() {
    local -n version=$1
    local result

    result="${version[0]}"

    for component in "${version[@]:1}"; do
        result="$result.$component"
    done

    echo "$result"
}

# Take a crate name as an argument and print its path in the sparse crates.io
# index (see https://doc.rust-lang.org/cargo/reference/registry-index.html).
sparse_index_path() {
    local name=$1
    local len=${#name}

    if (( len == 1 )); then
        echo "1/$name"
    elif (( len == 2 )); then
        echo "2/$name"
    elif (( len == 3 )); then
        echo "3/${name:0:1}/$name"
    else
        echo "${name:0:2}/${name:2:2}/$name"
    fi
}

# Take a crate name and a version as arguments. Return 0 if that version of
# the crate is already published on crates.io, and 1 otherwise.
#
# This is determined by querying the sparse crates.io inde. If the index can't
# be queried at all, abort the script: without this information we can't compute
# a meaningful publication plan (crates.io rejects duplicate versions, so
# blindly publishing everything would fail).
version_already_published() {
    local name=$1 version=$2
    local url response code

    url="${CRATES_IO_INDEX_URL:-https://index.crates.io}/$(sparse_index_path "$name")"

    response=$(mktemp)
    code=$(curl -sS --retry 2 --retry-delay 1 --max-time 30 -A nickel-release-script -o "$response" -w '%{http_code}' "$url") || {
        echo "[ERROR] Failed to query the crates.io index at $url" >&2
        rm -f "$response"
        cleanup
    }

    case $code in
        200)
            # Each line of the index entry is a JSON object with a `vers`
            # field. A fixed-string search is precise enough here.
            if grep -qF "\"vers\":\"$version\"" "$response"; then
                rm -f "$response"
                return 0
            else
                rm -f "$response"
                return 1
            fi
            ;;
        # A missing entry in the index means that the crate (or this specific
        # version) was never published.
        404)
            rm -f "$response"
            return 1
            ;;
        *)
            echo "[ERROR] Unexpected HTTP status code $code while querying $url" >&2
            rm -f "$response"
            cleanup
            ;;
    esac
}

# Go through a Cargo.toml file and bump all dependencies to local crates that are being updated (in practice, the crates populating version_map)
# Arguments:
# - $1: the type of Cargo.toml, either "workspace" or "crate"
# - $2: the path to the Cargo.toml file
# - $3: the version map, a bash associative array mapping updated crate names to
#   new versions. This argument is taken by nameref, so you must pass the name
#   of an existing variable containing the map, not a value. We do so because
#   passing associative arrays by value is painful in bash.
#
# For example:
# ```
#   local -A version_map
#   version_map["nickel-lang-core"]="1.2.3"
#   update_dependencies "workspace" "./Cargo.toml" version_map
# ```
update_dependencies() {
    local path_cargo_toml="$2"
    local -n local_version_map=$3

    # If we are looking at a crate's Cargo.toml file, the dependencies are
    # located at .dependencies. If we are looking at the workspace's Cargo.toml,
    # the dependencies are located at .workspace.dependencies. This difference
    # is abstracted away in `dependencies_path`
    local dependencies_path

    if [[ $1 == "workspace" ]]; then
        dependencies_path=".workspace.dependencies"
    elif [[ $1 == "crate" ]]; then
        dependencies_path=".dependencies"
    else
        echo "[Internal error] Invalid argument for update_dependencies(): expected 'crate' or 'workspace', got '$1'" >&2
        exit 1
    fi

    local -a dependencies
    readarray -t dependencies < <(tomlq -r '('$dependencies_path' | keys[])' "$path_cargo_toml")

    for dependency in "${dependencies[@]}"; do
        # If the dependency is in the version map, it means that we might have
        # bumped it as part of the release process. In that case, we need to
        # update the dependency to the new version.
        if [[ -v local_version_map["$dependency"] ]]; then
            # Cargo dependencies can be either specified as a simple version
            # string, as in
            # `foo_crate = "1.2.3"`
            # or as an object with a `version` field, as in
            # `foo_crate = { version = "1.2.3", features = ["bar"] }`
            # The updated thus depend on the type of the dependency field, which
            # can be determined by tomlq's `type` function
            local dependency_type
            local has_version

            dependency_type=$(tomlq -r '('$dependencies_path'."'"$dependency"'" | type)' "$path_cargo_toml")
            has_version=$(tomlq -r '('$dependencies_path'."'"$dependency"'" | has("version"))' "$path_cargo_toml")

            cleanup_actions+=('git restore '"$path_cargo_toml")

            if [[ $dependency_type == "string" ]]; then
                report_progress "Patching cross-dependency $dependency in $path_cargo_toml to version ${local_version_map[$dependency]}"
                # see [^tomlq-sed]
                sed -i 's/\('"$dependency"'\s*=\s*"\)[0-9]\+\.[0-9]\+\(\.[0-9]\+\)\?"/\1'"${local_version_map[$dependency]}"'"/g' "$path_cargo_toml"
            # Most of local crates use the workspace's version by default, i.e.
            # are of the form `foo_crate = { workspace = true }`. In that case,
            # the update is already taken care of when updating the workspace's
            # Cargo.toml, so we don't do anything if the dependency doesn't have
            # a version field
            elif [[ $dependency_type == "object" && $has_version == "true" ]]; then
                report_progress "Patching cross-dependency $dependency in $path_cargo_toml to version ${local_version_map[$dependency]}"
                # see [^tomlq-sed]
                # the regexp below recognizes dependencies of the form
                # `foo_crate = { version = "1.2.3", features = ["bar"], ..etc }`
                # Note that version must come first, which is the case currently
                # throughout the codebase
                sed -i 's/\('"$dependency"'\s*=\s*{\s*version\s*=\s*"\)[0-9]\+\.[0-9]\+\(\.[0-9]\+\)\?"/\1'"${local_version_map[$dependency]}"'"/g' "$path_cargo_toml"
            fi

            git add "$path_cargo_toml"
            cleanup_actions+=('git reset -- '"$path_cargo_toml")
        fi
    done
}

print_usage_and_exit() {
    echo "Usage: $0 <major|minor|patch>" >&2
    exit 1
}

# Report progress to the user with adapted indentation
report_progress() {
    echo "  -- $1"
}

trap cleanup ERR
set -eEuo pipefail

arg="${1:-}"

if [[ "$arg" == "" ]]; then
    echo "Missing argument" >&2
    print_usage_and_exit
elif [[ "$arg" != "major" && "$arg" != "minor" && "$arg" != "patch" ]]; then
    echo "Invalid argument: $arg" >&2
    print_usage_and_exit
fi

# A stack of actions to perform upon unexpected error. Cleanup actions are
# indeed popped from the top of cleanup_actions (that is, in reverse order, when
# seen as an array)
cleanup_actions=()

cat <<EOF
++ Nickel release script
++
++ This script will:
++
++ - Bump version numbers in Cargo.toml files
++ - Bump local dependencies to local crates accordingly
++ - Commit and push the changes on a new release branch
++ - Make the remote 'stable' branch point to the release branch
++ - Preprocess and publish the updated local crates to crates.io
++
++ Sanity checks (build, test, publish --dry-run etc.) are performed along the
++ way. In case of failure, this release script will its best to restore things
++ to the previous state as much as possible
EOF

confirm_proceed "++"
echo ""

# Moving to the root of the git project
cd "$(git rev-parse --show-toplevel)"

# Check that the working directory is clean
if [[ -n $(git status --untracked-files=no --porcelain) ]]; then
    confirm_proceed "++ [WARNING] Working directory is not clean. The cleanup code of this script might revert some of your uncommitted changes"
fi

git switch "$RELEASE_BASE_BRANCH" > /dev/null

echo "++ Prepare release branch from '$RELEASE_BASE_BRANCH'"

# Crates are separated into different categories.
#
# - The crates to bump are the local crates pinned with an explicit `version`
#   in the [workspace.dependencies]. The crates following the workspace version are
#   bumped automatically. The crates versioned independently but referenced in
#   workspace.dependencies are bumped (with the user's consent).
#   Crates not pinned by another member (e.g. `nickel-lang`) are bumped by hand
#   instead. They'll still be published if their version changed.
#
# - The crates that must not be published are marked `publish = false` in their
#   manifest, and are declared as path-only dependencies in
#   [workspace.dependencies]. cargo drops them automatically from the published
#   manifests, and the publication phase below excludes them as well.
#
# - Any other crate is publishable, and will be published iff its current
#   version isn't already on crates.io (see the crates.io index check below).

# The local crates pinned with an explicit version in
# [workspace.dependencies], as "<path> <name>" pairs.
readarray -t pinned_crates < <(
    tomlq -r '.workspace.dependencies | to_entries[]
              | select(.value | type == "object")
              | select(.value.version != null and .value.path != null)
              | "\(.value.path) \(.key)"' ./Cargo.toml
)

workspace_version=$(tomlq -r .workspace.package.version ./Cargo.toml)
workspace_version_array=()
readarray -td'.' workspace_version_array <<< "$workspace_version"

# We checked at the beginning of the script that $1 was either "major", "minor"
# or "patch", so we don't need to handle the catch-all case.
if [[ $1 == "major" ]]; then
    new_workspace_version=$((workspace_version_array[0] + 1)).0.0
elif [[ $1 == "minor" ]]; then
    new_workspace_version=${workspace_version_array[0]}.$((workspace_version_array[1] + 1)).0
elif [[ $1 == "patch" ]]; then
    new_workspace_version=${workspace_version_array[0]}.${workspace_version_array[1]}.$((workspace_version_array[2] + 1))
fi

confirm_proceed "  -- Updating to version $new_workspace_version"

report_progress "Creating release branch..."

release_branch="$new_workspace_version-release"

if git rev-parse --verify --quiet "$release_branch" > /dev/null; then
    confirm_proceed "  -- [WARNING] The branch '$release_branch' already exists. The script will skip forward to publication to crates.io (but still run checks)."
    git switch "$release_branch"

    report_progress "Building and running checks..."

    nix flake check
else
    git switch --create "$release_branch" > /dev/null
    cleanup_actions+=("git branch -d $release_branch")
    cleanup_actions+=('git switch '"$RELEASE_BASE_BRANCH")

    report_progress "Bumping workspace version number..."

    # see [^tomlq-sed]
    sed -i 's/^\(version\s*=\s*"\)[0-9]\+\.[0-9]\+\(\.[0-9]\+\)\?"$/\1'"$new_workspace_version"'"/g' ./Cargo.toml
    cleanup_actions+=("git reset -- ./Cargo.toml")

    git add ./Cargo.toml
    cleanup_actions+=("git restore ./Cargo.toml")

    report_progress "Bumping other crates version numbers..."

    for entry in "${pinned_crates[@]}"; do
        read -r crate_path crate_name <<< "$entry"
        crate_version_array=()
        read_crate_version "$crate_path" crate_version_array
        new_crate_version=${crate_version_array[0]}.$((crate_version_array[1] + 1)).0

        read -p "  -- $crate_name is currently in version $(print_version_array crate_version_array). Bump to the next version $new_crate_version [if no, you'll have a pause later to manually bump those versions if needed] (y/n) ?" -n 1 -r
        echo ""

        if [[ $REPLY =~ ^[Yy]$ ]]; then
          # see [^tomlq-sed]
          sed -i 's/^\(version\s*=\s*"\)[0-9]\+\.[0-9]\+\(\.[0-9]\+\)\?"$/\1'"$new_crate_version"'"/g' "$crate_path/Cargo.toml"
          cleanup_actions+=('git restore '"$crate_path/Cargo.toml")

          git add "$crate_path/Cargo.toml"
          cleanup_actions+=('git reset -- '"$crate_path/Cargo.toml")
        fi
    done

    read -n 1 -s -r -p "  -- Please manually update any crate version not automatically handled by this script so far if you need to, and then press any key to continue"
    echo ""

    # Because the user might have updated the version numbers manually, we need to
    # parse them again before updating cross-dependencies

    declare -A version_map

    for entry in "${pinned_crates[@]}"; do
        read -r crate_path crate_name <<< "$entry"
        crate_version_array=()
        read_crate_version "$crate_path" crate_version_array
        # Shellcheck isn't able to understand that we're passing `version_map`
        # to `update_dependencies` as a nameref and claims it's unused.
        # shellcheck disable=SC2034
        version_map[$crate_name]=$(print_version_array crate_version_array)
    done

    report_progress "Updating cross-dependencies..."

    # In practice, all the version pins to local crates live in the workspace's
    # [workspace.dependencies] (updated just below), but we conservatively scan
    # every member's manifest in case one pins a local dependency explicitly.
    readarray -t workspace_crates < <(
        cargo metadata --no-deps --offline --format-version 1 \
            | jq -r '.packages[].manifest_path | rtrimstr("/Cargo.toml")'
    )

    for crate in "${workspace_crates[@]}"; do
        update_dependencies "crate" "$crate/Cargo.toml" version_map
    done

    # Patch workspace dependencies
    update_dependencies "workspace" "./Cargo.toml" version_map
    # We need to update the lockfile here, at least for the crates that we
    # might have bumped (including manually). We changed manifests but Nix
    # tries to build with --frozen, which will fail if the lockfile is
    # outdated. `cargo update --workspace` only refreshes the entries of the
    # workspace members, leaving third-party dependencies untouched.
    cargo update --workspace > /dev/null
    cleanup_actions+=("git restore ./Cargo.lock")

    git add ./Cargo.lock
    cleanup_actions+=("git reset -- ./Cargo.lock")

    report_progress "Building and running checks..."

    nix flake check

    report_progress "Checks run successfully."
    confirm_proceed "  -- Please add the release notes to RELEASES.md if not already done and save. Then press 'y'."

    git add RELEASES.md
    cleanup_actions+=("git reset -- ./RELEASES.md")

    report_progress "Pushing the release branch..."

    git commit -m "[release.sh] update to $new_workspace_version"
    git push -u origin "$release_branch"

    report_progress "Saving current 'stable' branch to 'stable-local-save'..."

    # Delete the branch if already present, but if not, don't fail
    git branch -D stable-local-save &>/dev/null || true
    git checkout stable
    git branch stable-local-save

    report_progress "If anything goes wrong from now on, you can restore the previous stable branch by resetting stable to stable-local-save"

    confirm_proceed "  -- Pushing the release branch to 'stable' and making it the new default"

    git checkout stable
    git reset --hard "$release_branch"
    git push --force-with-lease

    git checkout "$release_branch"

    echo "++ Release branch successfully pushed!"
fi

# Reset cleanup actions as creating and pushing the release branch was successful
cleanup_actions=()

cat <<EOF
++ Release branch successfully pushed!
++ CAUTION: '$release_branch' won't be cleaned up automatically from there, even
++          if the publication fails. If you call this script again with an
++          existing release branch, you'll be asked if you want to resume from
++          here.
++
++ Now preparing the release to crates.io
EOF

# From now on, the set of crates to consider is derived from the manifests
# themselves, via cargo metadata. In particular:
#
# - the crates to publish are the workspace members that don't set
#   `publish = false` (cargo itself drops those from published manifests)
#
# - the binary crates to test for installation are the publishable members
#   that build a binary;
#
# - crates published with their own versioning scheme but not pinned anywhere
#   (e.g. `nickel-lang`) need no special handling: if their version didn't
#   change since the last release, they are skipped by the crates.io index
#   check below.
metadata=$(mktemp)
cleanup_actions+=("rm -f $metadata")
cargo metadata --no-deps --offline --format-version 1 > "$metadata"

# Directories of the publishable crates that build a binary.
readarray -t installables < <(
    jq -r '.packages[]
           | select(.publish == null)
           | select(any(.targets[]; (.kind | contains(["bin"]))))
           | .manifest_path
           | rtrimstr("/Cargo.toml")' "$metadata"
)
# Use paths relative to the repository root for a nicer output.
installables=("${installables[@]#$PWD/}")

# Generate the nickel grammar so that users of the published crate don't
# have to deal with lalrpop being slow.
#
# cargo check is the cheapest supported way to run just the build script
# https://github.com/rust-lang/cargo/issues/7178
# The output path is hard to predict (it contains a hash), so we find it
# using a clean output directory and some globbing
report_progress "Pre-generating the Nickel parser from the LALRPOP grammar"
temp_target_dir=$(mktemp -d)
cargo check -p nickel-lang-parser --target-dir="$temp_target_dir"
cp "$temp_target_dir"/debug/build/nickel-lang-parser-*/out/grammar.rs parser/src/grammar.rs
rm -rf "$temp_target_dir" || true
git add parser/src/grammar.rs
cleanup_actions+=("git reset -- parser/src/grammar.rs")

# Cargo requires a clean working tree to package a crate, but the generated
# grammar is a temporary artifact that isn't supposed to stay: commit it now,
# and reset it once the publication is done.
git commit -m "[release.sh][tmp] pre-generate the Nickel grammar for publication"
cleanup_actions+=("git reset --hard HEAD~")

# We have had reproducibility issues before due to the fact that when installing
# the version of say `nickel-lang-cli` from crates.io, Cargo doesn't pick the
# current workspace file `Cargo.lock`, but regenerates a fresh one. This can
# lead to a local installation of `nickel-lang-cli` succeeding, but after
# publication, the version on crates.io wouldn't install.
#
# This is a bit unsatisfactory, but a cheap way to have good faith that the
# published version correctly builds and install is to temporarily delete
# `Cargo.lock` and try to install the nickel crates locally
report_progress "Trying to install binary applications locally..."
report_progress "[WARNING] This will override your local Nickel installations"

rm -f ./Cargo.lock
cleanup_actions+=("git restore ./Cargo.lock")

for path in "${installables[@]}"; do
    report_progress "Installing \'$path\' locally..."
    cargo install --force --path "$path"
done

git restore ./Cargo.lock

report_progress "Successfully installed binary crates locally."

# crates.io rejects duplicate versions and cargo fails fast on them. Those
# crates are detected by querying the sparse crates.io index, and excluded from
# the publication.
#
# In cargo metadata's output, `publish` is null when the crate doesn't restrict
# publication, and an empty array when the manifest sets `publish = false`.
# cargo metadata also resolves versions inherited from the workspace
# (`version.workspace = true`), so no fallback is needed.
readarray -t publishable_crates < <(
    jq -r '.packages[] | select(.publish == null) | "\(.name) \(.version)"' "$metadata"
)
rm -f "$metadata"

report_progress "Checking which crates are already published on crates.io..."

to_publish=()
to_skip=()

for entry in "${publishable_crates[@]}"; do
    read -r crate_name crate_version <<< "$entry"

    if version_already_published "$crate_name" "$crate_version"; then
        report_progress "$crate_name $crate_version is already published: skipping"
        to_skip+=("$crate_name")
    else
        report_progress "$crate_name $crate_version will be published"
        to_publish+=("$crate_name")
    fi
done

if (( ${#to_publish[@]} == 0 )); then
    echo "++ All publishable crates are already published at their current version."
    echo "++ Nothing to publish."
else
    if (( ${#to_skip[@]} > 0 )); then
        skip_msg=", skipping already published: ${to_skip[*]}"
    else
        skip_msg=""
    fi

    confirm_proceed "Publishing ${to_publish[*]} to crates.io$skip_msg"

    publish_cmd=(cargo publish --workspace)

    if (( ${#to_skip[@]} > 0 )); then
        for crate_name in "${to_skip[@]}"; do
            publish_cmd+=(--exclude "$crate_name")
        done
    fi

    "${publish_cmd[@]}"
    report_progress "Successfully published: ${to_publish[*]}"
fi

report_progress "All done. Cleaning up..."

# Undo the temporary publication commit (pre-generated grammar).
git reset --hard HEAD~

cleanup_actions=()

cat <<EOF
++ SUCCESS
++
++ Successfully published to crates.io
++
++ Now, you need to:
++
++ - Do the GitHub release
++ - Redeploy the website
++
++ Please refer to RELEASING.md for more details
EOF

exit 0
