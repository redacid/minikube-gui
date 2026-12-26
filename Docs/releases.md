# Releases

For maintainers: what is published, how to publish it, and what to do when something goes wrong.

## What is published

Four things, independent of each other:

| What | Published by | Version is in | Where it appears |
|---|---|---|---|
| `mkctl` | `make release`, which pushes a tag `v1.2.3` | `Cargo.toml` | [Releases](https://github.com/redacid/minikube-gui/releases): deb, rpm, `tar.gz`, `SHA256SUMS` |
| [VM images](#vm-images) | a push to `main` that changes `minikube-iso` | `minikube-iso/versions` | Releases of their own, `iso-v1.38.1-1` |
| [DNS image](#dns-image) | a push to `main` that changes `build-ingress-dns` or `.cargo/config.toml` | `.cargo/config.toml` | GitHub Packages |
| Documentation | a push to `main` that changes `Docs`, a README or the changelog | none, always the newest | The [site](https://redacid.github.io/minikube-gui/) |

So a push to `main` never releases `mkctl`, but it can publish the other three. A version that is published is never
overwritten. To change something, publish the next version.

## Release mkctl

You need the right to push to `main`, and everything `make check` needs: Rust with clippy.

1. Merge what belongs into the release and wait until [CI](https://github.com/redacid/minikube-gui/actions/workflows/ci.yml)
   passes on `main`.
2. Update your copy. It must have no uncommitted changes:

    ```sh
    git switch main && git pull --ff-only origin main
    ```

3. Read what the release notes will say:

    ```sh
    make changelog
    ```

4. Release. **This publishes the version, without another question:**

    ```sh
    make release
    ```

5. Watch the [Release workflow](https://github.com/redacid/minikube-gui/actions/workflows/release.yml). It takes about five
   minutes. Then look at the release page and install a package from it.

### Choose the version

| Command | From 0.1.0 to | Use it for |
|---|---|---|
| `make release` | 0.1.1 | Fixes; nothing new to learn |
| `make release BUMP=minor` | 0.2.0 | New abilities; existing settings files and commands still work |
| `make release BUMP=major` | 1.0.0 | Changes that break settings files, commands or scripts |
| `make release NEW=0.5.0` | 0.5.0 | Naming the version yourself |

Before 1.0.0 a minor version may also break something; say so in the notes. A version has exactly three numbers. Previews
such as `1.0.0-rc.1` are not supported: to let someone try a build, [give them the packages](#packages-without-a-release).

### What make release does

On your computer, stopping at the first problem:

1. Checks that you are on `main`, have no uncommitted changes and match `origin/main`.
2. `make check`: linter and tests.
3. `make bump`: writes the version into `Cargo.toml` and `Cargo.lock`, the notes into `CHANGELOG.md`, and commits
   "Release 0.1.1".
4. `make tag`: makes the tag `v0.1.1`.
5. `make push-tag`: pushes `main` and the tag together. Either both arrive or neither.

On GitHub, after the tag arrives:

1. Checks that the tag is on `main`, matches `Cargo.toml`, has notes, and that the DNS image is public.
2. Runs the tests, builds the packages on Ubuntu 22.04 and installs the deb.
3. Compares the checksums and publishes the release with the notes from `CHANGELOG.md`.

### Edit the notes first

Go step by step instead of `make release`. Nothing leaves your computer before the last command:

```sh
make check
make bump BUMP=minor
```

Edit `CHANGELOG.md`, then:

```sh
git commit --all --amend --no-edit
make tag
make push-tag
```

To correct the text of a published release, change it on its page on GitHub and in `CHANGELOG.md`.

### Where the notes come from

They are the subjects of the commits since the last `v` tag, so write a subject for the user of `mkctl`:

| Subject begins with | Group in the notes |
|---|---|
| Add, `feat:` | Added |
| Fix, `fix:` | Fixed |
| Remove, Delete, Drop | Removed |
| `docs:`, `ci:`, `test:`, `style:`, `chore:`, Release | left out |
| anything else | Changed |

If everything is left out, the notes say "Maintenance only."

### Another server

`REMOTE` chooses where to push, `origin` if you leave it out:

```sh
make release REMOTE=upstream
```

The packages are built only where GitHub Actions run.

### Packages without a release

```sh
make dist
```

This builds the deb, the rpm, the `tar.gz` and `SHA256SUMS` in `target/dist`, and publishes nothing. They work on systems
with the same or a newer glibc than yours. Every run of CI has packages built on Ubuntu 22.04 too: open the run and download
**packages** at the bottom.

### Practice

In a clone with a local copy as its server nothing can reach GitHub:

```sh
git clone --bare . /tmp/practice.git
git clone /tmp/practice.git /tmp/practice
cd /tmp/practice && make release BUMP=minor
```

## VM images

[Patched VM images](minikube-iso.md#add-to-the-images) tells how to change what is in them. To publish:

1. Edit `minikube-iso/versions`. For a new minikube add a line such as `v1.39.0 1`. After a change in `features` raise the
   second number of every version that should get it.
2. Try it in a branch named `iso-...`. A push there builds and tests everything that is not published yet, and publishes
   nothing.
3. Merge into `main`. The [workflow](https://github.com/redacid/minikube-gui/actions/workflows/iso.yml) builds what is
   missing, starts each image in a VM, runs the checks and publishes `iso-v1.39.0-1`.

A build takes two to three hours for each version; they run side by side. All images have to pass: if one fails, none of this
run is published. The release has the ISO, its checksum, the configuration of the kernel, and the sources of the programs,
which their licenses require.

These releases are never marked as the latest one, so the latest release stays the one of `mkctl`. Removing a line from
`versions` only stops building; the published image stays.

## DNS image

The address of the image is built into `mkctl`, so a new image reaches users only with the next release of `mkctl`. Keep this
order:

1. Change `build-ingress-dns` and try it with `make dns-image-test`.
2. Raise the tag in `MKCTL_DNS_IMAGE` in `.cargo/config.toml`. Without a new tag nothing is published.
3. Push to `main` and wait for the [workflow](https://github.com/redacid/minikube-gui/actions/workflows/dns-image.yml).
4. Check that everyone can download it: `make dns-image-check`.
5. Release `mkctl`.

## When something goes wrong

| What happened | What to do |
|---|---|
| `make release` says main differs from origin | `git pull --ff-only origin main`, or push your commits first |
| It says to commit or stash changes | `git status` shows them; also files that are not in git count |
| The checks failed | Nothing was changed. Fix, push to `main`, release again |
| It stopped after "Release 0.1.1" was committed | Finish with `make tag push-tag`, or [undo it](#undo-a-release-that-was-not-pushed) |
| The push was rejected because `main` has moved on | Nothing was published. [Undo](#undo-a-release-that-was-not-pushed), then pull and release again |
| A job failed on GitHub for a passing reason, such as the network | Open the run and choose **Re-run failed jobs** |
| "is not published or not public" | The [DNS image](#dns-image) is missing or private. Fix that and re-run the job |
| The packages do not build | [Move the tag](#move-a-tag-that-has-no-release), if there is no release page yet |
| The published version has a bug | Fix it and release the next version. Do not replace its files: people have verified their checksums |

### Undo a release that was not pushed

This throws away the release commit and everything else on your `main` that is not on GitHub, so look first:

```sh
git log --oneline origin/main..main
```

```sh
git tag --delete v0.1.1
git reset --hard origin/main
```

### Move a tag that has no release

Only while the release page does not exist, because then nobody has the version yet:

```sh
git push --delete origin v0.1.1
git tag --delete v0.1.1
```

Commit the fix to `main`. The version and the notes are there already, so only tag again:

```sh
make check tag push-tag
```

### Take back a bad version

Release the fix if you can. Until then stop offering the bad version to installed copies, and make the previous one
the latest again:

```sh
gh release edit v0.1.1 --prerelease
gh release edit v0.1.0 --latest
```

## How users get it

Installed copies look at the releases of the repository every hour and offer the highest version whose tag is `vX.Y.Z`. Drafts and
pre-releases are not offered, so mark a release as a pre-release to try it first or to stop offering it. `mkctl` finds the files
by the ends of their names, `_amd64.deb`, `.x86_64.rpm` and `-linux-x86_64.tar.gz`: copies already installed cannot find
renamed ones.

## In a fork

- **Settings, Pages:** choose **GitHub Actions** as the source, or the site is not published.
- **DNS image:** put your own address into `MKCTL_DNS_IMAGE`. GitHub makes a new package private: after the first push open
  it, then **Package settings**, **Change visibility**, **Public**. Releases stop without that.
- **Updates and VM images:** put your repository into `MKCTL_REPO` in `.cargo/config.toml`, where `mkctl` looks for its new
  versions and for the VM images.
- **Links:** replace `redacid/minikube-gui` in the documentation, `mkdocs.yml` and `mkdocs.uk.yml`.

The workflows need no secrets: they use the token GitHub gives every run.
