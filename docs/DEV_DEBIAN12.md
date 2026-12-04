# Guía de desarrollo en Debian 12 (Bookworm)

Tine está configurado para compilar y ejecutarse tanto de forma **nativa en Debian 12** (GTK 4.8 + Libadwaita 1.2) como dentro de **Flatpak** (`org.gnome.Platform//47`).

---

## Opción 1: Desarrollo nativo (`apt` + `cargo`)

### 1. Instalar dependencias del sistema
Puedes ejecutar el script incluido:

```bash
chmod +x scripts/setup-debian12.sh
./scripts/setup-debian12.sh
```

O instalar manualmente:

```bash
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config libssl-dev \
  libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libglib2.0-dev-bin \
  git meson ninja-build python3-gi gir1.2-gtk-4.0 gir1.2-adw-1
```

> **Nota sobre `blueprint-compiler` en Debian 12:** Bookworm no incluye `blueprint-compiler` en sus repositorios por defecto. El script `scripts/setup-debian12.sh` lo instala en `/usr/local/bin/blueprint-compiler` desde el tag `v0.14.0`.

### 2. Instalar Rust (si aún no lo tienes)
```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
```

### 3. Compilar y ejecutar
```bash
# Tests del núcleo Git (sin necesidad de entorno gráfico)
cargo test -p tine-core

# Ejecutar la app
cargo run -p tine-app

# Abrir un repositorio directamente desde CLI
cargo run -p tine-app -- /ruta/a/tu/repo
```

---

## Opción 2: Desarrollo con Flatpak (entorno GNOME 47 aislado)

### 1. Instalar Flatpak y el SDK de GNOME + extensión de Rust
```bash
sudo apt-get install -y flatpak flatpak-builder
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user -y flathub \
  org.gnome.Platform//47 \
  org.gnome.Sdk//47 \
  org.freedesktop.Sdk.Extension.rust-stable//24.08
```

### 2. Compilar e instalar el build de desarrollo
```bash
flatpak-builder --user --install --force-clean build-dir \
  build-aux/flatpak/io.github.gerardoibarra.Tine.Devel.yml
```

### 3. Ejecutar
```bash
flatpak run io.github.gerardoibarra.Tine.Devel
```

---

## Regla de compatibilidad (Debian 12 + Flatpak)
Mientras mantengamos soporte nativo para Debian 12 Bookworm:
- En `Cargo.toml`, mantenemos `gtk4` en `v4_8` y `libadwaita` en `v1_2`.
- Evitamos widgets introducidos en Libadwaita 1.4+ (como `AdwToolbarView` o `AdwNavigationSplitView`) y APIs de GTK 4.10+ (como `GtkFileDialog`), usando equivalentes compatibles (`GtkBox` + `AdwHeaderBar`, `GtkPaned`, `GtkFileChooserNative`) que funcionan tanto en Debian 12 como en Flatpak GNOME 47.
