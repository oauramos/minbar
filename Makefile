# MinBar build.
#   make                  the Rust executables (target/release) and the Simple Icons font into fonts/
#                         (fonts/HackNerdFont-MinBar.ttf is committed: scripts/hack-subset.sh)
#   make install PREFIX=… the install layout (Homebrew and Nix run this):
#       bin/minbar                                    the one executable: the CLI, and by the name it
#                                                     runs under, menus / mic-cam / menubar-alpha
#       libexec/minbar/{menus,menubar-alpha,mic-cam}  links to bin/minbar
#       libexec/minbar/clawd-hook                     clawd's Claude Code hook, lean: it runs at
#                                                     every Claude Code event
#       libexec/minbar/minbar-bar                     the bar (mb-render), which MinBar.app runs
#       share/minbar/bar/minbarrc                     the bar's config program, a file of its own:
#                                                     the bar realpath()s its config, a link would
#                                                     run as minbar
#       share/minbar/{clawd,fonts,app}
#   make check            cargo fmt --check, clippy, the tests
#
# Private frameworks (SkyLight) are looked up at run time, so the build needs
# only the macOS SDK.

CARGO     ?= cargo
PREFIX    ?= /usr/local
# Where the files are found at run time, baked into the executables for the
# launchd agents and clawd's hooks: Homebrew installs into a versioned Cellar
# but runs through opt/. Only `install` bakes it; a plain build finds its
# files next to itself.
RUNTIME_PREFIX ?= $(PREFIX)
# Extra PATH directories the CLI puts before the user's.
EXTRA_PATH ?=
BUILD     := build
RELEASE   := target/release

# Simple Icons as a font (CC0): brand logos Nerd Fonts lacks (Tailscale).
# Codepoints change per release, so fonts/simple-icons.tsv maps slug -> glyph
# and mb-conf's si_glyph looks them up. Homebrew passes its staged resource as
# SI_DIR and Nix its fetched tarball as SI_TARBALL (no network in either build);
# otherwise the tarball is downloaded here.
SI_VERSION := 16.32.0
SI_SHA256  := ba62d72011035947551db0b89f4d84814d8208c8c7b06f3f48f3ede38a20ff11
SI_URL     := https://registry.npmjs.org/simple-icons-font/-/simple-icons-font-$(SI_VERSION).tgz
SI_TARBALL ?= $(BUILD)/simple-icons-font-$(SI_VERSION).tgz

.PHONY: all binaries fonts install check clean

all: binaries fonts

binaries:
	$(CARGO) build --release --locked -p minbar -p mb-bar -p mb-clawd -p mb-render

fonts: fonts/simple-icons.tsv

$(BUILD)/simple-icons-font-$(SI_VERSION).tgz:
	@mkdir -p $(@D)
	curl -fsSL -o $@.part $(SI_URL)
	echo "$(SI_SHA256)  $@.part" | shasum -a 256 -c -
	mv $@.part $@

# minbar-glyphs turns the font's JSON into the slug -> glyph table. One rule
# writes both files (macOS make 3.81 has no grouped targets). SI_DIR: the
# package already unpacked (Homebrew stages its resource there); otherwise the
# tarball is unpacked into build/si.
fonts/simple-icons.tsv: $(if $(SI_DIR),,$(SI_TARBALL))
	@mkdir -p fonts
	$(CARGO) build --release --locked -p mb-tools
	@if [ -n "$(SI_DIR)" ]; then src="$(SI_DIR)"; \
	else mkdir -p $(BUILD)/si && tar -xzf $(SI_TARBALL) -C $(BUILD)/si && src=$(BUILD)/si; fi; \
	[ -d "$$src/font" ] || src="$$src/package"; \
	echo "fonts from $$src"; \
	cp "$$src/font/SimpleIcons.otf" fonts/SimpleIcons.otf && \
	$(RELEASE)/minbar-glyphs "$$src/font/simple-icons.json" > fonts/simple-icons.tsv

install: fonts
	MINBAR_PREFIX_BAKED=$(RUNTIME_PREFIX) MINBAR_ROOT_BAKED=$(RUNTIME_PREFIX)/share/minbar \
	MINBAR_LIBEXEC_BAKED=$(RUNTIME_PREFIX)/libexec/minbar MINBAR_PATH_BAKED=$(EXTRA_PATH) \
	  $(CARGO) build --release --locked -p minbar -p mb-bar -p mb-clawd -p mb-render
	install -d $(PREFIX)/bin $(PREFIX)/libexec/minbar $(PREFIX)/share/minbar/bar
	install -m 0755 $(RELEASE)/minbar $(PREFIX)/bin/minbar
	install -m 0755 $(RELEASE)/minbarrc $(PREFIX)/share/minbar/bar/minbarrc
	install -m 0755 $(RELEASE)/minbar-clawd-hook $(PREFIX)/libexec/minbar/clawd-hook
	install -m 0755 $(RELEASE)/minbar-bar $(PREFIX)/libexec/minbar/minbar-bar
	for t in menus menubar-alpha mic-cam; do ln -sf ../../bin/minbar $(PREFIX)/libexec/minbar/$$t; done
	cp -R clawd fonts app LICENSE NOTICE.md $(PREFIX)/share/minbar/

check:
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	$(CARGO) test --workspace --locked

clean:
	$(CARGO) clean
	rm -rf $(BUILD) fonts/SimpleIcons.otf fonts/simple-icons.tsv
