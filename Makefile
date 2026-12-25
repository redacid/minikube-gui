VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
# What `make dev` and `make run` start: gui, tui, status, ...
ARGS ?= gui

# Keeps the home folder of whoever builds out of the messages inside the binary.
export RUSTFLAGS += --remap-path-prefix=$(HOME)=~ --remap-path-prefix=$(CURDIR)=.

BIN   := target/release/mkctl
PKG   := target/package
STAGE := $(PKG)/stage
DIST  := target/dist
SITE  := target/site
# Address of the project for links on the site to files that are not a part of it.
REPO_URL ?=
# The image built into mkctl.
MKCTL_DNS_IMAGE ?= $(shell sed -n 's/^MKCTL_DNS_IMAGE = "\(.*\)"/\1/p' .cargo/config.toml)

.PHONY: help dev run build lint test check stage deb rpm packages tarball dist clean-packages site dns-image dns-image-test dns-image-check release release-check
.DEFAULT_GOAL := help

## Build for development and start (ARGS="gui --nodes", ARGS=tui)
dev:
	cargo run -- $(ARGS)

## Build optimized and start, same ARGS
run:
	cargo run --release -- $(ARGS)

## Build the optimized binary target/release/mkctl
build:
	cargo build --release --locked

## Run the linter, warnings are errors
lint:
	cargo clippy --all-targets --locked -- -D warnings

## Run the tests
test:
	cargo test --locked

## Run the linter and the tests
check: lint test

# Files of both packages, laid out as they are installed.
stage: build
	rm -rf $(STAGE)
	install -Dm755 $(BIN) $(STAGE)/usr/bin/mkctl
	install -Dm644 packaging/mkctl.desktop $(STAGE)/usr/share/applications/mkctl.desktop
	install -Dm644 LICENSE $(STAGE)/usr/share/doc/mkctl/copyright

## Build the Debian and Ubuntu package in target/dist
deb: stage
	packaging/build-deb.sh $(VERSION) $(STAGE) $(PKG)/deb $(DIST)

## Build the Fedora, RHEL and openSUSE package in target/dist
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
packages: deb rpm

## Build an archive with the binary for other systems in target/dist
tarball: stage
	mkdir -p $(DIST)
	tar -czf $(DIST)/mkctl-$(VERSION)-linux-x86_64.tar.gz --owner=0 --group=0 \
		-C $(CURDIR)/$(STAGE)/usr/bin mkctl -C $(CURDIR) README.md LICENSE

## Build everything a release has, with checksums, in an empty target/dist
dist:
	rm -rf $(DIST)
	$(MAKE) packages tarball
	cd $(DIST) && sha256sum * > SHA256SUMS

# rustdoc needs a title in the first line; a page without one gets the name of its file.
## Build the documentation site in target/site
site:
	rm -rf $(SITE)
	mkdir -p $(SITE)/Docs $(PKG)/site/Docs
	for page in README.md Docs/*.md; do \
		{ head -n 1 "$$page" | grep '^# ' > /dev/null || printf '# %s\n\n' "$$(basename "$$page" .md)"; cat "$$page"; } \
			> "$(PKG)/site/$$page"; \
		rustdoc "$(PKG)/site/$$page" -o "$(SITE)/$$(dirname "$$page")" --html-in-header packaging/site-head.html || exit 1; \
	done
	mv $(SITE)/README.html $(SITE)/index.html
	cp -r Docs/images $(SITE)/Docs/
	# rustdoc numbers the sections from 0.1
	sed -i -E 's/(title="[^"]*">|<a class="doc-anchor"[^>]*>§<\/a>)0(\.[0-9]+)+ /\1/g; s/(<a class="doc-anchor"[^>]*>)§/\1/g' \
		$(SITE)/index.html $(SITE)/Docs/*.html
	sed -i -E 's#href="\.\./README\.md"#href="../index.html"#g; s#href="((Docs/)?[a-z-]+)\.md"#href="\1.html"#g' \
		$(SITE)/index.html $(SITE)/Docs/*.html
	$(if $(REPO_URL),sed -i -E \
		-e 's#href="(\.\./)?(AGENTS\.md|LICENSE|build-ingress-dns|\.cargo/[^"]*)"#href="$(REPO_URL)/blob/HEAD/\2"#g' \
		$(SITE)/index.html $(SITE)/Docs/*.html)

## Test the server of the patched ingress DNS (needs Docker)
dns-image-test:
	docker build --target test build-ingress-dns

## Build the image of the patched ingress DNS (needs Docker)
dns-image:
	docker build --tag $(MKCTL_DNS_IMAGE) --label org.opencontainers.image.source=$(REPO_URL) \
		--label org.opencontainers.image.licenses=MIT build-ingress-dns

# Whether everyone can download the image; used by the workflows.
dns-image-check:
	@DOCKER_CONFIG=$$(mktemp -d) docker manifest inspect $(MKCTL_DNS_IMAGE) > /dev/null || \
		{ echo "$(MKCTL_DNS_IMAGE) is not published or not public"; exit 1; }

## Commit and tag a new version (NEW=0.2.0); pushing the tag publishes it
release:
	@echo "$(NEW)" | grep -Eqx '[0-9]+\.[0-9]+\.[0-9]+' || { echo "Usage: make release NEW=0.2.0"; exit 1; }
	@test -z "$$(git status --porcelain)" || { echo "Commit or stash your changes first"; exit 1; }
	@! git rev-parse -q --verify "refs/tags/v$(NEW)" > /dev/null || { echo "Tag v$(NEW) already exists"; exit 1; }
	sed -i '0,/^version = .*/s//version = "$(NEW)"/' Cargo.toml
	cargo update --offline --package mkctl
	$(MAKE) check
	git diff --quiet || git commit -m "release $(NEW)" Cargo.toml Cargo.lock
	git tag -a "v$(NEW)" -m "mkctl $(NEW)"
	@echo "Publish it with: git push REMOTE HEAD v$(NEW)"

# Used by the release workflow: the tag has to match the version in Cargo.toml.
release-check:
	@test "$(TAG)" = "v$(VERSION)" || { echo "Tag $(TAG) does not match version $(VERSION) in Cargo.toml"; exit 1; }

## Delete the built packages
clean-packages:
	rm -rf $(PKG) $(DIST)

help:
	@echo "Usage: make <target>"
	@awk '/^## /{h=substr($$0,4);next} /^[a-z-]+:/{if(h)printf "  %-16s %s\n",substr($$1,1,index($$1,":")-1),h} {h=""}' Makefile
