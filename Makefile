PREFIX ?= /usr
BINDIR ?= $(PREFIX)/bin
FCITX_LIBDIR ?= $(PREFIX)/lib/fcitx5
FCITX_ADDONDIR ?= $(PREFIX)/share/fcitx5/addon
FCITX_IMDIR ?= $(PREFIX)/share/fcitx5/inputmethod
LICENSEDIR ?= $(PREFIX)/share/licenses/jime

CXX ?= g++
CXXFLAGS ?= -O2
JIME_CXXFLAGS := -std=c++20 -fPIC
JIME_LDFLAGS := -Wl,--exclude-libs,ALL
FCITX_CFLAGS := $(shell pkg-config --cflags Fcitx5Core Fcitx5Utils 2>/dev/null)
FCITX_LIBS := $(shell pkg-config --libs Fcitx5Core Fcitx5Utils 2>/dev/null)

JIME_BIN := target/release/jime
JIME_STATICLIB := target/release/libjime.a
JIME_ADDON := target/release/libfcitx5_jime.so

# The model is a release asset, not in the repository; JIME works without it.
MODEL := data/kanaformer.bin
MODEL_RELEASE ?= v0.9.0
MODEL_URL ?= https://github.com/takumiymd/jime/releases/download/$(MODEL_RELEASE)/kanaformer.bin
MODEL_SHA256 := $(shell cut -d' ' -f1 data/kanaformer.sha256)

.PHONY: all cli fcitx5 test bench clean install install-user check-built model check-model

all: cli fcitx5

cli:
	cargo build --release

fcitx5: cli
	@if [ -z "$(FCITX_LIBS)" ]; then \
		echo "error: pkg-config cannot find Fcitx5Core/Fcitx5Utils (install the fcitx5 development files)" >&2; \
		exit 1; \
	fi
	$(CXX) $(CXXFLAGS) $(JIME_CXXFLAGS) -shared $(FCITX_CFLAGS) csrc/fcitx5_jime.cpp $(JIME_STATICLIB) $(LDFLAGS) $(JIME_LDFLAGS) $(FCITX_LIBS) -o $(JIME_ADDON)

test:
	cargo test

bench: cli
	./$(JIME_BIN) benchmark

model: $(MODEL)

$(MODEL): data/kanaformer.sha256
	@if [ -f "$@" ] && echo "$(MODEL_SHA256)  $@" | sha256sum -c --status; then \
		touch "$@"; \
	else \
		echo "downloading $(MODEL_URL)"; \
		curl -fL --retry 3 -o "$@.part" "$(MODEL_URL)" && \
		echo "$(MODEL_SHA256)  $@.part" | sha256sum -c --quiet && \
		mv "$@.part" "$@"; \
	fi

check-model:
	@echo "$(MODEL_SHA256)  $(MODEL)" | sha256sum -c --quiet

check-built:
	@for f in $(JIME_BIN) $(JIME_ADDON); do \
		if [ ! -f "$$f" ]; then \
			echo "error: $$f not found; run 'make' before 'make install'" >&2; \
			exit 1; \
		fi; \
	done

install: check-built
	install -Dm755 $(JIME_BIN) "$(DESTDIR)$(BINDIR)/jime"
	install -Dm755 $(JIME_ADDON) "$(DESTDIR)$(FCITX_LIBDIR)/libfcitx5_jime.so"
	install -Dm644 data/fcitx5/addon/jime.conf "$(DESTDIR)$(FCITX_ADDONDIR)/jime.conf"
	install -Dm644 data/fcitx5/inputmethod/jime.conf "$(DESTDIR)$(FCITX_IMDIR)/jime.conf"
	install -Dm644 LICENSE "$(DESTDIR)$(LICENSEDIR)/LICENSE"
	install -Dm644 THIRD_PARTY_LICENSES.md "$(DESTDIR)$(LICENSEDIR)/THIRD_PARTY_LICENSES.md"
	@if [ -f $(MODEL) ]; then \
		echo "$(MODEL_SHA256)  $(MODEL)" | sha256sum -c --quiet && install -Dm644 $(MODEL) "$(DESTDIR)$(PREFIX)/share/jime/kanaformer.bin"; \
	else \
		echo "note: no $(MODEL), so JIME will convert with its dictionary alone (run 'make model')"; \
	fi

install-user: check-built
	install -Dm755 $(JIME_BIN) "$(HOME)/.local/bin/jime"
	install -Dm755 $(JIME_ADDON) "$(HOME)/.local/lib/fcitx5/libfcitx5_jime.so"
	install -Dm644 data/fcitx5/addon/jime.conf "$(HOME)/.local/share/fcitx5/addon/jime.conf"
	install -Dm644 data/fcitx5/inputmethod/jime.conf "$(HOME)/.local/share/fcitx5/inputmethod/jime.conf"
	install -Dm644 LICENSE "$(HOME)/.local/share/licenses/jime/LICENSE"
	install -Dm644 THIRD_PARTY_LICENSES.md "$(HOME)/.local/share/licenses/jime/THIRD_PARTY_LICENSES.md"
	@if [ -f $(MODEL) ]; then \
		echo "$(MODEL_SHA256)  $(MODEL)" | sha256sum -c --quiet && install -Dm644 $(MODEL) "$(HOME)/.local/share/jime/kanaformer.bin"; \
	else \
		echo "note: no $(MODEL), so JIME will convert with its dictionary alone (run 'make model')"; \
	fi

clean:
	cargo clean
