VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# What `make dev` and `make run` start: gui, tui, status, ...
ARGS ?= gui

# Keeps the home folder of whoever builds out of the messages inside the binary.
export RUSTFLAGS += --remap-path-prefix=$(HOME)=~ --remap-path-prefix=$(CURDIR)=.

BIN   := target/release/mkctl
PKG   := target/package
STAGE := $(PKG)/stage
DIST  := target/dist
SITE_VENV := target/site-venv
# Address of the project, written into the DNS image.
REPO_URL ?=
# The image built into mkctl.
MKCTL_DNS_IMAGE ?= $(shell sed -n 's/^MKCTL_DNS_IMAGE = "\(.*\)"/\1/p' .cargo/config.toml)

# The next release: NEW, or the current version with one part raised.
BUMP   ?= patch
NEXT    = $(or $(NEW),$(shell echo $(VERSION) | awk -F. -v part=$(BUMP) '\
	part == "major" { print $$1 + 1 ".0.0" } part == "minor" { print $$1 "." $$2 + 1 ".0" } part == "patch" { print $$1 "." $$2 "." $$3 + 1 }'))
REMOTE ?= origin

.DEFAULT_GOAL := help

##@ Development

## Build for development and start (ARGS="gui --nodes", ARGS=tui)
.PHONY: dev
dev:
	cargo run -- $(ARGS)

## Build optimized and start, same ARGS
.PHONY: run
run:
	cargo run --release -- $(ARGS)

## Build the optimized binary target/release/mkctl
.PHONY: build
build:
	cargo build --release --locked

## Run the linter, warnings are errors
.PHONY: lint
lint:
	cargo clippy --all-targets --locked -- -D warnings

## Run the tests
.PHONY: test
test:
	cargo test --locked

## Run the linter and the tests
.PHONY: check
check: lint test

##@ Packages

# Files of both packages, laid out as they are installed.
.PHONY: stage
stage: build
	rm -rf $(STAGE)
	install -Dm755 $(BIN) $(STAGE)/usr/bin/mkctl
	install -Dm644 packaging/mkctl.desktop $(STAGE)/usr/share/applications/mkctl.desktop
	install -Dm644 packaging/icon.svg $(STAGE)/usr/share/icons/hicolor/scalable/apps/mkctl.svg
	install -Dm644 packaging/icon.png $(STAGE)/usr/share/icons/hicolor/256x256/apps/mkctl.png
	install -Dm644 LICENSE $(STAGE)/usr/share/doc/mkctl/copyright

## Build the Debian and Ubuntu package in target/dist
.PHONY: deb
deb: stage
	packaging/build-deb.sh $(VERSION) $(STAGE) $(PKG)/deb $(DIST)

## Build the Fedora, RHEL and openSUSE package in target/dist
.PHONY: rpm
rpm: stage
	rm -rf $(PKG)/rpm
	mkdir -p $(DIST)
	rpmbuild -bb packaging/mkctl.spec \
		--define "_topdir $(CURDIR)/$(PKG)/rpm" \
		--define "_rpmdir $(CURDIR)/$(DIST)" \
		--define "_build_name_fmt %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm" \
		--define "stage $(CURDIR)/$(STAGE)" \
		--define "app_version $(VERSION)"

## Build both packages
.PHONY: packages
packages: deb rpm

## Build an archive with the binary for other systems in target/dist
.PHONY: tarball
tarball: stage
	mkdir -p $(DIST)
	tar -czf $(DIST)/mkctl-$(VERSION)-linux-x86_64.tar.gz --owner=0 --group=0 \
		-C $(CURDIR)/$(STAGE)/usr/bin mkctl -C $(CURDIR) README.md LICENSE

## Build everything a release has, with checksums, in an empty target/dist
.PHONY: dist
dist:
	rm -rf $(DIST)
	$(MAKE) packages tarball
	cd $(DIST) && sha256sum * > SHA256SUMS

## Delete the built packages
.PHONY: clean-packages
clean-packages:
	rm -rf $(PKG) $(DIST)

##@ Documentation

# The site generator in its own Python environment, with the versions and checksums of requirements.txt.
$(SITE_VENV)/ready: packaging/site/requirements.txt
	python3 -m venv $(SITE_VENV)
	$(SITE_VENV)/bin/pip install --quiet --disable-pip-version-check --require-hashes -r $<
	touch $@

## Build the documentation site in target/site (needs Python 3.11 or newer)
.PHONY: site
site: $(SITE_VENV)/ready
	NO_MKDOCS_2_WARNING=1 $(SITE_VENV)/bin/mkdocs build --strict
	NO_MKDOCS_2_WARNING=1 $(SITE_VENV)/bin/mkdocs build --strict --config-file mkdocs.uk.yml

## Show the documentation site at http://127.0.0.1:8000 and update it while you write (SITE=mkdocs.uk.yml: Ukrainian)
.PHONY: site-serve
site-serve: SITE = mkdocs.yml
site-serve: $(SITE_VENV)/ready
	NO_MKDOCS_2_WARNING=1 $(SITE_VENV)/bin/mkdocs serve --config-file $(SITE)

##@ VM image

## Build a VM image with our features, a version from minikube-iso/versions (ISO=v1.38.1; needs Docker, 30 GB, hours)
.PHONY: iso
iso:
	@test -n "$(ISO)" || { echo "Usage: make iso ISO=v1.38.1"; exit 1; }
	minikube-iso/build.sh $(ISO)

## Start the image built by `make iso` in a VM and check it (ISO=v1.38.1; needs KVM and QEMU)
.PHONY: iso-test
iso-test:
	minikube-iso/test.sh $(ISO)

# Used by the workflow: text of the release page of an image.
.PHONY: iso-notes
iso-notes:
	@echo "minikube $(ISO) VM image for the VM drivers (kvm2, qemu2, virtualbox) on x86_64, with what these need:"
	@for feature in minikube-iso/features/*/; do echo "- $$(basename $$feature)"; done
	@printf '\n%s\n' "Built from the minikube sources with the additions of minikube-iso/features. minikube itself is the official one. \
	The .sources.tar file has the sources of the programs in the image and what is needed to build it again."

##@ DNS image

## Test the server of the patched ingress DNS (needs Docker)
.PHONY: dns-image-test
dns-image-test:
	docker build --target test build-ingress-dns

## Build the image of the patched ingress DNS (needs Docker)
.PHONY: dns-image
dns-image:
	docker build --tag $(MKCTL_DNS_IMAGE) --label org.opencontainers.image.source=$(REPO_URL) \
		--label org.opencontainers.image.licenses=MIT build-ingress-dns

# Whether everyone can download the image; used by the workflows.
.PHONY: dns-image-check
dns-image-check:
	@DOCKER_CONFIG=$$(mktemp -d) docker manifest inspect $(MKCTL_DNS_IMAGE) > /dev/null || \
		{ echo "$(MKCTL_DNS_IMAGE) is not published or not public"; exit 1; }

##@ Release

## Show what the changelog of the next release will say
.PHONY: changelog
changelog:
	@packaging/changelog.sh new

## Commit the next version and its changelog (BUMP=patch, minor, major or NEW=1.2.3)
.PHONY: bump
bump:
	@echo "$(NEXT)" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || { echo "Usage: make $@ BUMP=patch|minor|major, or NEW=1.2.3"; exit 1; }
	@test "$$(printf '%s\n' $(VERSION) $(NEXT) | sort -V | tail -n 1)" = "$(NEXT)" || { echo "$(NEXT) is older than $(VERSION)"; exit 1; }
	@test -z "$$(git status --porcelain)" || { echo "Commit or stash changes first"; exit 1; }
	@! git rev-parse -q --verify "refs/tags/v$(NEXT)" > /dev/null || { echo "Tag v$(NEXT) already exists"; exit 1; }
	sed -i '0,/^version = .*/s//version = "$(NEXT)"/' Cargo.toml
	cargo update --offline --package mkctl
	packaging/changelog.sh add $(NEXT)
	git diff --quiet || git commit -m "Release $(NEXT)" Cargo.toml Cargo.lock CHANGELOG.md

## Tag the last commit with the version in Cargo.toml
.PHONY: tag
tag:
	@test -z "$$(git status --porcelain)" || { echo "Commit or stash changes first"; exit 1; }
	$(MAKE) release-check TAG=v$(VERSION)
	git tag -a "v$(VERSION)" -m "mkctl $(VERSION)"

## Push main and the tag to REMOTE; GitHub Actions then publish the release
.PHONY: push-tag
push-tag:
	git push --atomic $(REMOTE) "v$(VERSION)^{commit}:refs/heads/main" "refs/tags/v$(VERSION)"

## Release the current main: check, bump, tag, push-tag (BUMP=patch, minor, major or NEW=1.2.3)
.PHONY: release
release:
	@test "$$(git branch --show-current)" = main || { echo "Switch to main first"; exit 1; }
	@test -z "$$(git status --porcelain)" || { echo "Commit or stash changes first"; exit 1; }
	git fetch --tags $(REMOTE) main
	@test "$$(git rev-parse HEAD)" = "$$(git rev-parse FETCH_HEAD)" || \
		{ echo "main differs from $(REMOTE): push or pull first. To finish a release that was not pushed: make push-tag"; exit 1; }
	$(MAKE) check
	$(MAKE) bump
	$(MAKE) tag
	$(MAKE) push-tag

# Used by the release workflow: the tag must match the version in Cargo.toml and have release notes.
.PHONY: release-check
release-check:
	@test "$(TAG)" = "v$(VERSION)" || { echo "Tag $(TAG) does not match version $(VERSION) in Cargo.toml"; exit 1; }
	@packaging/changelog.sh show $(VERSION) > /dev/null || { echo "CHANGELOG.md has nothing about $(VERSION)"; exit 1; }

# Used by the release workflow: text of the release page.
.PHONY: release-notes
release-notes:
	@packaging/changelog.sh show $(VERSION)

# "##@" starts a group, "##" describes the target below it. Colors only in a terminal.
.PHONY: help
help:
	@if [ -t 1 ] && [ -z "$$NO_COLOR" ]; then color=1; fi; awk -v color=$$color ' \
		function paint(code, text) { return color ? "\033[" code "m" text "\033[0m" : text } \
		BEGIN { print "Usage: make " paint("36", "<target>") } \
		/^##@ / { print "\n" paint("1;33", substr($$0, 5)); next } \
		/^## / { about = substr($$0, 4); next } \
		/^\.PHONY/ { next } \
		about && /^[a-z-]+:/ { sub(/:.*/, ""); print "  " paint("36", sprintf("%-16s", $$0)) " " about } \
		{ about = "" }' Makefile
