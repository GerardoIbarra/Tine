FLATPAK_MANIFEST := build-aux/flatpak/io.github.gerardoibarra.Tine.Devel.yml
FLATPAK_APP_ID   := io.github.gerardoibarra.Tine.Devel

.PHONY: help setup-debian12 test run check fmt flatpak-deps flatpak-build flatpak-run

help:
	@echo "Comandos disponibles:"
	@echo "  make setup-debian12  Instala dependencias nativas + blueprint-compiler en Debian 12"
	@echo "  make test            Corre tests unitarios de tine-core"
	@echo "  make run             Compila y ejecuta tine-app (usa REPO=/ruta para abrir uno)"
	@echo "  make check           Corre rustfmt --check y clippy en todo el workspace"
	@echo "  make fmt             Formatea todo el código con cargo fmt"
	@echo "  make flatpak-deps    Instala SDK GNOME 47 + extensión rust-stable en Flathub"
	@echo "  make flatpak-build   Compila e instala el build Flatpak de desarrollo"
	@echo "  make flatpak-run     Ejecuta la app desde Flatpak"

setup-debian12:
	chmod +x scripts/setup-debian12.sh
	./scripts/setup-debian12.sh

test:
	cargo test -p tine-core

run:
	cargo run -p tine-app -- $(REPO)

check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings

fmt:
	cargo fmt --all

flatpak-deps:
	flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
	flatpak install --user -y flathub \
		org.gnome.Platform//47 \
		org.gnome.Sdk//47 \
		org.freedesktop.Sdk.Extension.rust-stable//24.08

flatpak-build:
	flatpak-builder --user --install --force-clean build-dir $(FLATPAK_MANIFEST)

flatpak-run:
	flatpak run $(FLATPAK_APP_ID)
