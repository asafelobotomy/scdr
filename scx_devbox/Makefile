CLANG    ?= clang
CC       ?= cc
BPFTOOL  ?= bpftool
PREFIX   ?= /usr/local
UNITDIR  ?= /etc/systemd/system
DOCDIR   ?= $(PREFIX)/share/doc/scx_devbox
BUILD    ?= build
ARCH     := $(shell uname -m | sed -e 's/x86_64/x86/' -e 's/aarch64/arm64/')

# CFLAGS/LDFLAGS from the environment (e.g. makepkg) apply to the loader only.
CFLAGS   ?= -O2 -g -Wall -Wextra
BPF_CFLAGS := -O2 -g -Wall -Wno-missing-declarations -target bpf -D__TARGET_ARCH_$(ARCH) \
              -mcpu=v3 -I$(BUILD) -Isrc

all: $(BUILD)/scx_devbox $(BUILD)/latbench

$(BUILD)/latbench: tools/latbench.c | $(BUILD)
	$(CC) $(CPPFLAGS) $(CFLAGS) $< -o $@ $(LDFLAGS)

$(BUILD):
	mkdir -p $@

# CO-RE: the types come from a sched_ext kernel's BTF, and libbpf relocates
# field offsets for the kernel it loads on. The running kernel's when it has
# sched_ext, else the newest installed Arch kernel headers' vmlinux (a build
# machine or container: linux-headers ships it), so the prebuilt scdr-bin can
# be built anywhere.
HAS_SCX = $(BPFTOOL) btf dump file $(1) format c 2>/dev/null | grep -q 'struct sched_ext_ops {'
VMLINUX_BTF ?= $(shell if $(call HAS_SCX,/sys/kernel/btf/vmlinux); then echo /sys/kernel/btf/vmlinux; \
	else for f in $$(ls -1 /usr/lib/modules/*/build/vmlinux 2>/dev/null | sort -V -r); do \
	if $(call HAS_SCX,$$f); then echo $$f; exit 0; fi; done; echo /sys/kernel/btf/vmlinux; fi)

$(BUILD)/vmlinux.h: | $(BUILD)
	$(BPFTOOL) btf dump file $(VMLINUX_BTF) format c > $@

$(BUILD)/devbox.bpf.o: src/devbox.bpf.c $(wildcard src/devbox*.h) $(BUILD)/vmlinux.h
	$(CLANG) $(BPF_CFLAGS) -c $< -o $@

$(BUILD)/devbox.bpf.skel.h: $(BUILD)/devbox.bpf.o
	$(BPFTOOL) gen skeleton $< name scx_devbox > $@

$(BUILD)/scx_devbox: src/devbox.c $(wildcard src/*.h) $(BUILD)/devbox.bpf.skel.h
	$(CC) $(CPPFLAGS) $(CFLAGS) -I$(BUILD) -Isrc $< -o $@ $(LDFLAGS) -lbpf -lelf -lz

install: $(BUILD)/scx_devbox
	install -Dm755 $(BUILD)/scx_devbox $(DESTDIR)$(PREFIX)/bin/scx_devbox
	install -Dm644 README.md $(DESTDIR)$(DOCDIR)/README.md
	install -dm755 $(DESTDIR)$(UNITDIR)
	sed -e 's|@BINDIR@|$(PREFIX)/bin|' -e 's|@DOCDIR@|$(DOCDIR)|' \
		dist/scx_devbox.service > $(DESTDIR)$(UNITDIR)/scx_devbox.service
	chmod 644 $(DESTDIR)$(UNITDIR)/scx_devbox.service

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/scx_devbox \
	      $(DESTDIR)$(UNITDIR)/scx_devbox.service
	rm -rf $(DESTDIR)$(DOCDIR)

clean:
	rm -rf $(BUILD)

.PHONY: all install uninstall clean
