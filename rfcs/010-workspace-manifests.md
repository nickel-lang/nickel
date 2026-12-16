---
feature: Workspace manifests
start-date: 2026-12-10
author: Mathieu Boespflug
---

# Workspace manifests

## Motivation

### Dependencies outside of packages

[RFC006][] introduced package management, so that code can be reused
across projects. The basic unit of distribution for code in Nickel is
the *package*. Packages can depend on other packages, so packages
themselves can reuse code. The missing piece is that there is no such
first-class notion of project yet in Nickel, or *workspace*, so to
reuse code, we are forced to make the root of our project a package.
This is unnatural because,

1. While code in a package is meant to be reused across projects, code
   in a project is not.
2. Packages are published in one or more *registries*. As such,
   a package has a unique identity, typically just a name, along with
   a version number, authorship information and other assorted
   metadata. But no such things are relevant for projects. It's
   awkward to have to invent a dummy name and version.

In short, we don't want a project to be modelled as a package, but we
do want what a package affords us. Being able to reuse code from
elsewhere is one affordance. But there are others we'd like packages
to have, which are relevant in projects just as well, like
root-relative imports.

### Relative imports

As projects get large, dumping all configuration files in a single
directory becomes increasingly untenable. In the limit, we have
projects like [Nixpkgs][] with tens of thousands of Nix files. Smaller
projects also benefit from some structure. But you end up soon enough
with ladders of varying size prefixing all import paths, as in
`"../../../lib/foo.ncl"`. This makes the dependency tree hard to
visualize at first glance because imports are not greppable, absent
canonical names for them. Pervasive relative imports are one of the
original sins of JavaScript, which the JavaScript world has had to
cope with since. The [arguments][js-the-fork] against relative imports
variously put forward include:

1. The path doesn't tell you where anything lives.
2. Imports can't be copy/pasted.
3. The ladder to climb out of directories breaks when files move.
4. The ladder to climb out of directories is tedious to write.

Different frameworks have adopted different solutions, leading to
fragmentation. We ought to get ahead of this fragmentation in Nickel.

In Python, [PEP 8][] recommends project-relative imports over
file-relative imports, invoking readability.

Nickel does have a simple solution already: a search path for imports,
which can be set on the command line, or through the
`NICKEL_IMPORT_PATH` environment variable. Put an `index.ncl` file at
the root of the project that exposes everything else, put the root in
the import path, and import it as `import "index.ncl"` from anywhere.
The problems are that,

1. a search path for imports is a form of impurity, hurting
   reproducibility. The meaning of the current source file depends on
   command-line flags and environment variables, not a specification.
   Case in point:
2. populating the import path affects the evaluation of code inside
   packages, which therefore behave differently in your project and in
   mine, or indeed fail differently, hampering reuse. Example: say
   a package has a `src/lib.ncl` file and that `main.ncl` at the root
   of the package mistakenly imports it with `import "lib.ncl"`. If
   I have another `lib.ncl` at the root of my project, available
   through the import path, then that one will be picked erroneously,
   when in your project the package code will fail.

Import paths should be a property of the package, so that packages can
control it through their package manifest. But equally, there ought to
be a manifest for projects, where it ought to be possible to set the
import path declaratively.

### Self-contained packages

As the basic unit of distribution for code, outside of its declared
dependencies, a package must be self contained, lest we run into
reproducibility problems, as above. This implies that a package is
relocatable, otherwise there is an implied dependency on the
environment. But packages today are not, in general, relocatable.
Consider the following package manifest:

```nickel
{
  name = "foo",
  version = "0.1.0",
  authors = "someone",
  dependencies = {
    bar = 'Path "../bar",
  }
} | std.package.Manifest
```

This package might work fine on my machine, but it will fail on your
machine if I give you `foo` without also giving you `bar` and having
you store `bar` exactly where `foo` expects.

## Proposal

### Workspace vs package

Like in Bazel, Go, Python, Rust and others, we need the notion of
a *workspace*. In Bazel specifically, a workspace is a root "module".
A module typically has a name, a version, and declared dependencies on
other modules. Modules are always identified by name, so the declared
dependencies never mention tarball archives, Git repositories, local
paths, or wherever else the dependency may be located. A module can be
published in a registry. The dependencies in that case must all come
from the registry, so no additional information is considered.
However, a module can also contain any number of overrides, specifying
an alternate source outside of the registry for some dependencies.
Those overrides can be considered, but only in a context where the
module is the root module, i.e. only when it is the workspace we are
working in. That is, overrides are development-only dependencies.

To achieve a clean separation between shareable but non-composable
workspaces on one side, and self-contained, composable packages on the
other, we propose to adopt essentially the same model in Nickel as the
tried and tested Bazel model. The main difference in our design is
that instead of mixing package dependencies and overrides in the same
file, we have both a package manifest and a workspace manifest.

Before we continue, some definitions are in order:

* *registry*: a database of packages. A registry is identified by
  a URL.
* *package*: a collection of package versions, which serves as a unit
  in the dependency graph.
* *package version*: a collection of source files including a package
  manifest.
* *package manifest*: a specification of package metadata like name,
  version, authorship, dependencies, etc.
* *dependency*: a mapping between a package alias and a predicate
  specifying which package versions the alias is allowed to resolve
  to.
* *package alias*: a name standing for the entry point of a package
  version selected by the package manager, used in `import`
  expressions.
* *workspace*: a collection of source files optionally including
  a workspace manifest. A workspace can declare dependencies on
  packages in the manifest. A workspace is always at the root of the
  dependency graph (workspaces cannot depend on each other).
* *workspace manifest*: a specification of workspace metadata like
  which import path to search, dependencies, and overrides to the
  location of transitive (both direct and indirect) dependencies.
* *package override*: mapping between a package name and a package
  version location (Git repository, local path, etc).

We propose a new `Nickel-wrk.ncl` file as the workspace manifest. Its
format is given by the `std.workspace.Manifest` contract, defined as
follows:

```nickel
{
  minimal_nickel_version | std.package.SemverPrefix,
  registries
    | Array String
    | doc "Lookup package versions in one registry after the next until successful."
    | default = ["git+https://github.com/nickel-lang/nickel-mine"],
  import_path
    | Array String
    | doc "Same as --import-path and NICKEL_IMPORT_PATH environment variable."
    | optional,
  dependencies
    | { _ : std.package.PackageReq }
    | default
    = {},
  overrides
    | { _ :
      [|
        'Path String,
        'Git std.package.GitDependency,
        'Index std.package.IndexDependency
      |]
      }
    | default
    = {},
}
```

where `std.package.PackageReq` is a coercion (normalizing contract)
from a string to a value satisfying the following contract:

```nickel
{ name | String, version | std.package.SemverReq }
```

Overrides map a package name to a local path, a revision in a Git
repository, or a substitute entry in a registry (a package index), as
defined in [RFC006][]. In the future, we could add tarballs and other
variants.

Under [RFC006][], to import packages, the package manifest is
required. Such a file is found by searching up from the file being
evaluated. We propose that before a file is evaluated, a workspace
manifest is looked up in the same way once (and only once), starting
from the current working directory of the evaluator. All dependencies
in the workspace manifest or in the package manifest in the same
directory are resolved to specific package versions, after applying
any overrides from the workspace manifest (if one was found) to all
transitive dependencies. The results of the resolution are written out
to a lock file. Then, during evaluation, the lock file is used to
resolve imports in any file, as per [RFC006][].

It is an error to have dependencies declared in both the workspace and
workspace manifests if both are in the same directory.

In a package manifest, the contract for the `dependencies` field is
changed to match the contract given above for the same field in the
workspace manifest. This is a breaking change, but the implementation
status of [RFC006][] is still experimental.

The following illustrates various scenarios.

### Project file layout scenarios

**No workspace manifest.** In this scenario, the project is a single
package, whose source files might import from other packages, declared
as *package dependencies* in the package manifest. There are no
overrides, therefore no dependencies located in development-only
remote Git repositories or local checkouts somewhere in the file
system.

```text
a/
├── Nickel-pkg.ncl
├── Nickel.lock
└── main.ncl
```

**No package manifest.** In this scenario, the project is a workspace
containing no packages — just bare files, which might import packages
declared as *workspace dependencies* in the workspace manifest.

```text
b/
├── Nickel-wrk.ncl
├── Nickel.lock
├── foo.ncl
└── bar.ncl
```

**Workspace and package manifests in the same directory.** This
scenario is a variation of the first scenario, where we do have
overrides.

```text
c/
├── Nickel-wrk.ncl
├── Nickel-pkg.ncl
├── Nickel.lock
└── main.ncl
```

**Workspace manifest and multiple package manifests.** In this
scenario, the project includes multiple packages, whose names `pkg1`,
`pkg2` are listed as dependencies and their locations are given as
local path overrides in the workspace manifest. The workspace source
files might import from other packages declared as workspace
dependencies in the workspace manifest.

```text
d/
├── Nickel-wrk.ncl
├── Nickel.lock
├── pkg1
│   ├── Nickel-pkg.ncl
│   └── main.ncl
├── pkg2
│   ├── Nickel-pkg.ncl
│   └── main.ncl
├── foo.ncl
└── bar.ncl
```

For that matter, `pkg1`, `pkg2` could even live outside of directory
`d/`. That's fine, so long as the overrides contain the correct paths
to locate them.

### Example manifests

An example workspace manifest:

```nickel
{
  minimal_nickel_version = "1.0",
  import_path = ["."],
  dependencies = {
    ha = "home-assistant",
  },
  overrides = {
    github-dependabot = 'Index { name = "github-dependabot", version = "1.0" },
    github-actions = 'Git { url = "https://github.com/example/github-actions" },
    home-assistant = 'Path "../home-assistant",
  }
} | std.workspace.Manifest
```

An example package manifest:

```nickel
{
  name = "demo",
  version = "0.1.0",
  authors = "someone",
  minimal_nickel_version = "1.10",
  import_path = ["src"],
  dependencies = {
    dependabot = "github-dependabot^1.2.3",
    gha = "github-actions=0.1.1",
    prom2 = "prometheus^2.0",
    prom3 = "prometheus^3.0",
  }
} | std.package.Manifest
```

Notice that since the `dependencies` field would now be a dictionary
mapping to package requirements always and not one of several
variants, we can succinctly write these requirements as a string and
let a coercion check that the requirements are well formed, as hoped
for in [RFC006][].

### Restrictions

1. Paths in workspaces are unrestricted. In packages, only relative
   references are allowed and relative references cannot dereference
   the parent directory link of the package's root directory.
2. An import path set on the command line or in an environment
   variable does not apply inside a package or a workspace.

## Assessment

With the introduction of workspace files, we can now declare
dependencies without having to define a new package with a dummy name,
dummy version, dummy author, etc. We have a place to hang settings
declaratively that affect the meaning of our configurations, like the
import path, even when outside the scope of a package. And that place
doesn't have the restrictions imposed otherwise imposed on a package
to safeguard reproducibility of reusable code.

The distinction between workspace and package derives from a similar
distinction in Go, which features a `go.work` file in multi-module
workspaces, as well as a `go.mod` file in each module listing the
dependencies of the module (a "module" is Go parlance for the unit of
distribution, which is a package in our case).

By design, dependencies compose whereas overrides do not. As
a consequence, an override must be copied in every workspace that
needs it. Say two workspaces depend on package A. Say both workspaces
want to patch a dependency B of A. Then both workspaces must say how
to do so. We believe this is a fair trade-off. Overrides are for
development only. If the same overrides are repeated many times across
many workspaces then it's the sign that it's time for a new package to
be added to the registry to avoid yet more duplication.

## Alternatives

### Single manifest file

In Rust, there is only `Cargo.toml`. This manifest sometimes defines
a workspace together with a "root package", sometimes is a "virtual
manifest" if packages are all defined in their own `Cargo.toml`
elsewhere, and sometimes doesn't define workspace at all. This design
is similar to Bazel's in that there is only a single kind of manifest.
Deno likewise has a single `deno.json` for both purposes.

We could do the same in Nickel, but,

1. it would be less idiomatic. With two files, each has its own
   contract (`std.package.Manifest` and `std.workspace.Manifest`), so
   workspace-only fields cannot appear in a package manifest and vice
   versa.
2. Separate workspace and package manifest files makes it easier to
   enforce restrictions on paths in packages that don't apply in
   a workspace.
3. It's clear from the list of files in the project whether we are
   dealing with a package meant to be published and shared via
   a registry, or a non-reusable workspace.
4. The package manifest mentions only what is relevant for
   distribution. If a user needs to override a dependency temporarily
   for development purposes, they can do so in separate file that they
   need not even commit to source control, without the risk of
   committing the change to `Nickel-pkg.ncl` by mistake.

[js-the-fork]: https://medium.com/thefork/escaping-relative-import-paths-hell-in-javascript-9f258baeb15e
[nixpkgs]: https://github.com/nixos/nixpkgs
[pep 8]: https://peps.python.org/pep-0008/
[rfc006]: https://github.com/nickel-lang/nickel/blob/master/rfcs/006-package-management.md
