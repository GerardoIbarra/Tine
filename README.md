# Tine

> Cliente Git nativo, rápido y minimalista para Linux, inspirado en [Fork](https://git-fork.com/) y construido con **Rust**, **GTK 4** y **Libadwaita**.

*(Nombre sugerido: **Tine** — una púa de un tenedor / fork. Alternativas: **Graft**, **Prong**.)*

---

## Objetivo del proyecto

Ofrecer en Linux la experiencia que hace grande a Fork en macOS/Windows:
- **Arranque instantáneo** y consumo mínimo de RAM (sin Electron ni WebViews).
- **Integración nativa** con el escritorio Linux (GTK 4 + Libadwaita, tema oscuro/claro automático, atajos nativos).
- **Flujo Git visual sin fricción:** grafo de commits claro, staging por archivo/hunk/línea, diffs rápidos y operaciones seguras.

---

## Stack tecnológico

| Capa | Tecnología | Por qué |
| --- | --- | --- |
| Lenguaje | **Rust** | Rendimiento nativo, seguridad de memoria, concurrencia sin data races. |
| UI | **GTK 4 + Libadwaita (`gtk4-rs`, `libadwaita`)** | 100% nativo en Linux, acelerado por GPU (GSK), bajo consumo. |
| Declaración de vistas | **Blueprint (`.blp`)** | Sintaxis limpia y legible que compila a GTK `.ui` templates. |
| Diffs y código | **GtkSourceView 5 (`sourceview5`)** | Resaltado de sintaxis nativo y soporte de esquemas de color. |
| Grafo de commits | **`GtkListView` + `GtkSnapshot`** | Lista virtualizada (soporta +100k commits) con trazado de ramas acelerado por GPU. |
| Motor Git (Híbrido) | **`gix` (gitoxide) + `git` CLI** | Lectura ultrarrápida en memoria + compatibilidad total con SSH, GPG, hooks y LFS al escribir. |
| Concurrencia | **`tokio` + `async-channel` + `glib`** | La UI nunca se congela; todo I/O de Git corre fuera del hilo principal. |
| File Watching | **`notify`** | Detecta cambios en `.git/` y working tree con debounce automático. |
| Empaquetado | **Flatpak + Cargo** | Distribución estándar y aislada en cualquier distro Linux. |

---

## Arquitectura

La aplicación sigue una arquitectura **desacoplada en capas** con flujo unidireccional de datos. El núcleo Git (`tine-core`) no tiene ninguna dependencia de GTK, lo que permite probar la lógica y el algoritmo del grafo con `cargo test` sin levantar interfaz gráfica.

```mermaid
flowchart TD
    subgraph UI["tine-ui (Hilo Principal — GLib / GTK4)"]
        Win["AdwApplicationWindow"]
        Sidebar["SidebarView\n(Branches, Tags, Remotes, Stashes)"]
        Graph["CommitGraphView\n(GtkListView + GtkSnapshot)"]
        Diff["DiffView\n(GtkSourceView 5 + Hunk Staging)"]
        Status["WorkingTreeView\n(Staged / Unstaged)"]
        Store["AppState / RepoStore"]
    end

    subgraph Bridge["Canal Asíncrono"]
        CmdCh["Command Channel\n(UI -> Worker)"]
        EvtCh["Event Channel\n(Worker -> glib::spawn_future_local)"]
    end

    subgraph Core["tine-core (Tokio Worker Pool)"]
        Service["RepoService"]
        Layout["GraphLayoutEngine\n(Cálculo de carriles y colores)"]
        Reader["GitReader\n(gix: log, status, diff, refs)"]
        Runner["GitCliRunner\n(git: commit, push, pull, rebase)"]
        Watcher["FsWatcher\n(notify + debounce)"]
    end

    Win --> Sidebar & Graph & Diff & Status
    Store --> Sidebar & Graph & Diff & Status
    UI -- "RepoCommand" --> CmdCh
    CmdCh --> Service
    Service --> Reader & Runner & Layout
    Watcher -- "FsChanged" --> Service
    Service -- "RepoEvent" --> EvtCh
    EvtCh --> Store
```

### Decisiones clave de arquitectura

1. **Motor Git híbrido (el secreto de los clientes rápidos):**
   - **Lectura (`gix`):** Abrir repos, recorrer el historial, calcular diffs y listar ramas se hace directo en Rust sin levantar procesos hijos por cada operación.
   - **Escritura y red (`git` CLI):** `commit`, `fetch`, `pull`, `push`, `merge`, `rebase` y `apply` (para staging de hunks) se ejecutan invocando el binario `git` del sistema. Esto garantiza compatibilidad automática con `ssh-agent`, firmas GPG, credential helpers, git hooks y `.gitconfig` del usuario.

2. **UI siempre a 60 FPS:**
   - El hilo principal de GTK **nunca** ejecuta operaciones de disco ni red.
   - Cada acción de usuario envía un `RepoCommand` al worker pool (`tokio`).
   - El worker responde con `RepoEvent` hacia el `MainContext` de GLib para actualizar el `GListStore` que alimenta las vistas virtualizadas.

3. **Grafo de commits virtualizado:**
   - En lugar de dibujar un canvas gigante para todo el historial, cada fila de `GtkListView` recibe un `GraphRowLayout` precalculado por `tine-core` (qué líneas pasan, qué nodo se dibuja, qué ramas se unen o bifurcan) y lo pinta con `gtk::Snapshot`.

---

## Estructura del repositorio (Cargo Workspace)

```text
tine/
├── Cargo.toml                  # Workspace root
├── data/
│   ├── icons/                  # Íconos SVG de la app
│   ├── ui/                     # Plantillas Blueprint (.blp)
│   └── io.github.user.Tine.desktop.in
├── build-aux/
│   └── flatpak/                # Manifiesto Flatpak para desarrollo y release
└── crates/
    ├── tine-core/              # Lógica pura de Git y grafo (0% GTK)
    │   └── src/
    │       ├── model/          # Commit, Branch, DiffFile, DiffHunk, FileStatus
    │       ├── git/
    │       │   ├── reader.rs   # Lectura rápida con gix
    │       │   └── cli.rs      # Operaciones de escritura/red con git CLI
    │       ├── graph/          # Algoritmo de asignación de carriles (lanes)
    │       └── watcher.rs      # Observador del repo con debounce
    ├── tine-ui/                # Widgets GTK4 / Libadwaita
    │   └── src/
    │       ├── window.rs       # AdwApplicationWindow + pestañas por repo
    │       ├── sidebar.rs      # Árbol de ramas, remotes, tags, stashes
    │       ├── graph_view.rs   # GtkListView + dibujo del grafo
    │       ├── diff_view.rs    # Visor de diff + botones Stage/Discard Hunk
    │       └── working_tree.rs # Panel de cambios locales y caja de commit
    └── tine-app/               # Punto de entrada binario y configuración
        └── src/main.rs
```

---

## Roadmap por fases (ritmo de tiempos libres)

- [x] **Fase 0 — Skeleton:** Cargo workspace, ventana `AdwApplicationWindow` con Blueprint, abrir carpeta de repo local, `RepoService` asíncrono, persistencia XDG de repos recientes, CI en Debian 12 y manifiesto Flatpak.
- [x] **Fase 1 — Solo lectura (layout estilo Fork):** Leer historial con `gix`, listar ramas/remotes/tags en sidebar con filtro, mostrar commits en `GtkListView` con badges de refs e inspector inferior (`Commit` / `Changes` con diff coloreado y vista en paralelo).
- [x] **Fase 2 — Grafo de commits + Statistics:** Algoritmo de carriles en `tine-core` + renderizado con `gtk::Snapshot`, avatares de autor, pestañas multi-repo (`Adw.TabBar`) y vista de **Estadísticas del repositorio** (gráficas Cairo, filtro por rango de fechas, filtro por contribuidor, `--no-merges` y filtro de bots).
- [x] **Fase 3 — Flujo diario (MVP):** Working tree (`Cambios` staged/unstaged con diff en vivo), stage/unstage/discard por archivo, commit/amend, menú contextual (clic derecho en commits y ramas) para checkout, crear/eliminar ramas, tags, cherry-pick y abrir en GitHub/GitLab.
- [ ] **Fase 4 — Remotes y watcher:** Fetch, pull, push con barra de progreso + auto-refresh al detectar cambios externos.
- [ ] **Fase 5 — Features pro (estilo Fork):** Interactive rebase visual, stashes, Quick Launch (`Ctrl+K`), búsqueda rápida de commits y soporte multi-pestaña (`Adw.TabBar`).

---

## Instalación y desarrollo en Debian 12 (Bookworm)

### Opción A — Nativa (`apt` + Rust)

```bash
# 1. Clonar el repositorio
git clone https://github.com/GerardoIbarra/Tine.git
cd Tine

# 2. Instalar dependencias de Debian 12 (GTK 4, Libadwaita, blueprint-compiler, etc.)
make setup-debian12

# 3. Instalar Rust (solo si aún no lo tienes)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"

# 4. Correr tests y ejecutar en modo desarrollo
make test
make run
# O abrir un repositorio directamente:
make run REPO=/ruta/a/tu/repo
```

Para instalarlo en tu usuario y abrirlo desde el menú de aplicaciones (con soporte de auto-actualización en 1 clic):

```bash
cargo install --path crates/tine-app
install -Dm644 data/io.github.gerardoibarra.Tine.desktop.in ~/.local/share/applications/io.github.gerardoibarra.Tine.desktop
install -Dm644 data/icons/hicolor/scalable/apps/io.github.gerardoibarra.Tine.svg ~/.local/share/icons/hicolor/scalable/apps/io.github.gerardoibarra.Tine.svg
```

### Opción B — Flatpak (entorno GNOME 47 aislado)

```bash
# 1. Clonar el repositorio
git clone https://github.com/GerardoIbarra/Tine.git
cd Tine

# 2. Instalar Flatpak (si aún no lo tienes)
sudo apt-get update && sudo apt-get install -y flatpak flatpak-builder

# 3. Descargar runtime GNOME 47 + SDK de Rust (solo la primera vez)
make flatpak-deps

# 4. Compilar e instalar en tu usuario
make flatpak-build

# 5. Ejecutar (o abrirlo desde tu menú de aplicaciones)
make flatpak-run
```

### Otros sistemas Linux (Fedora / Ubuntu / Debian 13+)

```bash
# Toolchain de Rust
rustup update stable

# Fedora
sudo dnf install gtk4-devel libadwaita-devel gtksourceview5-devel blueprint-compiler

# Ubuntu / Debian 13+
sudo apt install build-essential pkg-config libssl-dev libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev blueprint-compiler

# Ejecutar y correr tests
cargo test -p tine-core
cargo run -p tine-app
```

> Más detalles y reglas de compatibilidad en [`docs/DEV_DEBIAN12.md`](docs/DEV_DEBIAN12.md).

### Publicar una nueva versión (GitHub Releases + auto-updater)

Sube `version` en el `Cargo.toml` raíz, haz commit y crea un tag `v*`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions (`.github/workflows/release.yml`) compilará automáticamente el `.deb`, el binario `tine-app-linux-x86_64.tar.gz` y `SHA256SUMS` en GitHub Releases, y la app avisará a los usuarios que hay una nueva versión disponible.
